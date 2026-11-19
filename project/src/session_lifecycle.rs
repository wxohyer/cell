//! Exact lifecycle observations and explicit project-wide discard share the save lane.
use super::*;
use cell_semantics::{SemanticSnapshot, diff_complete_snapshots};
use cell_storage::OperationContext;
use std::collections::BTreeSet;

const MAX_DISCARD_BYTES: usize = 512 * 1024 * 1024;
/// Complete typed result stays below the existing 16 MiB automation envelope.
/// A caller may impose a smaller transport budget before invoking this command.
pub const PROJECT_SESSION_DISCARD_MAX_RECEIPT_BYTES: usize = 8 * 1024 * 1024;
const MAX_DISCARD_DIFF_BYTES: usize = PROJECT_SESSION_DISCARD_MAX_RECEIPT_BYTES - 64 * 1024;
const MAX_DISCARD_NODES: usize = 100_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSessionLifecycleStatus {
    pub project: db::ProjectId,
    pub published_revision: ProjectRevision,
    pub cursor: ProjectEditCursor,
    pub saved_through: ProjectEditCursor,
    pub recovery_synced: ProjectEditCursor,
    pub unpublished: bool,
    pub fully_published: bool,
    pub save_in_flight: bool,
    pub publication_uncertain: bool,
    pub recovery_required: bool,
}

/// Successful real discard intentionally retires the entire author Undo/Redo
/// branch. A fully-published no-op is Validated and retains cursor and history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectSessionDiscardResult {
    pub command: ProjectCommandResult,
    pub from: ProjectEditCursor,
    pub to: ProjectEditCursor,
}

pub(super) struct DiscardPublication {
    before: crate::publication::ProjectHead,
    after: crate::publication::ProjectHead,
    catalog: Vec<u8>,
    session: Vec<u8>,
    objects: BTreeMap<db::BlobId, u64>,
    images: BTreeMap<String, Option<db::BlobId>>,
    pub(super) next_cursor: ProjectEditCursor,
    pub(super) epoch: u64,
    pub(super) policy_generation: u64,
    pub(super) adapter_count: usize,
}

fn error(code: ProjectErrorCode, message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(code, message)
}
fn budget() -> ProjectCommandError {
    error(
        ProjectErrorCode::BudgetExceeded,
        "discard complete comparison exceeds budget",
    )
}
fn encode_error(e: impl std::fmt::Display) -> ProjectCommandError {
    error(ProjectErrorCode::InvalidRequest, e.to_string())
}
fn receipt(
    head: &crate::publication::ProjectHead,
    image: &[u8],
    catalog: &[u8],
) -> Result<crate::ProjectPublicationReceipt, crate::ProjectCommitError> {
    let mut paths = BTreeMap::new();
    paths.insert(
        crate::publication::PROJECT_HEAD_PATH.into(),
        Some(db::BlobId::for_bytes(&serde_json::to_vec(head)?)),
    );
    let catalog: db::ResourceCatalog = serde_json::from_slice(catalog)?;
    if let Some(hash) = catalog.project_manifest_hash {
        paths.insert("project.json".into(), Some(hash));
    }
    Ok(crate::ProjectPublicationReceipt {
        paths,
        head_storage_image: Some(db::BlobId::for_bytes(image)),
    })
}

// Discard never overwrites mutable Content or project.json. Check their saved
// source images independently of the Desktop watcher, including during reconcile.
async fn verify_discard_images<S: AsyncStorage>(
    storage: &S,
    images: &BTreeMap<String, Option<db::BlobId>>,
) -> Result<(), crate::ProjectCommitError> {
    let mut remaining = MAX_DISCARD_BYTES as u64;
    for (name, expected) in images {
        let path = cell_storage::VirtualPath::new(cell_storage::StorageScheme::Project, name)?;
        let actual = match storage.metadata_async(&path).await {
            Err(cell_storage::StorageError::NotFound(_)) => None,
            Err(e) => return Err(e.into()),
            Ok(meta) => {
                if meta.is_directory || meta.len > remaining {
                    return Err(crate::ProjectCommitError::InvalidPlan(
                        "discard source image exceeds budget or is not a file".into(),
                    ));
                }
                let bytes = storage
                    .read_async(&path, &OperationContext::default().with_budget(meta.len))
                    .await?;
                if bytes.len() as u64 != meta.len {
                    return Err(crate::ProjectCommitError::PreconditionConflict {
                        path: name.clone(),
                    });
                }
                remaining -= meta.len;
                Some(db::BlobId::for_bytes(&bytes))
            }
        };
        if actual != *expected {
            return Err(crate::ProjectCommitError::PreconditionConflict { path: name.clone() });
        }
    }
    Ok(())
}

pub(super) async fn publish_discard<S: AsyncStorage>(
    storage: &S,
    frozen: &DiscardPublication,
) -> Result<crate::ProjectPublicationReceipt, crate::ProjectCommitError> {
    let publisher =
        crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(storage));
    verify_discard_images(storage, &frozen.images).await?;
    let prepared = publisher
        .prepare_checked_with_object_dependencies(
            frozen.after.commit_id,
            Some(&frozen.before),
            frozen.after.generation,
            &frozen.catalog,
            &frozen.session,
            &[],
            &BTreeMap::new(),
            &BTreeMap::new(),
            &frozen.objects,
        )
        .await?;
    let head = publisher.publish(prepared).await?;
    if head != frozen.after {
        return Err(crate::ProjectCommitError::InvalidPlan(
            "discard published a different frozen Head".into(),
        ));
    }
    verify_discard_images(storage, &frozen.images)
        .await
        .map_err(|e| crate::ProjectCommitError::RecoveryRequired {
            path: crate::publication::PROJECT_HEAD_PATH.into(),
            message: format!("discard Head published but mutable source changed: {e}"),
        })?;
    receipt(
        &head,
        &crate::publication::head_storage_bytes(&head)?,
        &frozen.catalog,
    )
}

pub(super) async fn reconcile_discard<S: AsyncStorage>(
    storage: &S,
    frozen: &DiscardPublication,
    old_confirmed: &mut bool,
) -> Result<crate::ProjectPublicationReceipt, ProjectCommandError> {
    let publisher =
        crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(storage));
    // Caller already settled the original journal. Exact Head includes commit,
    // parent and both immutable roots; equal generation/body alone is insufficient.
    let (head, image, catalog, session) = publisher
        .load_state_with_head_image()
        .await
        .map_err(|e| persistence_error(e.into()))?
        .ok_or_else(|| {
            error(
                ProjectErrorCode::RecoveryRequired,
                "discard Head is missing",
            )
        })?;
    if head == frozen.after && catalog == frozen.catalog && session == frozen.session {
        verify_discard_images(storage, &frozen.images)
            .await
            .map_err(|e| persistence_error(e.into()))?;
        return receipt(&head, &image, &catalog).map_err(|e| persistence_error(e.into()));
    }
    if head == frozen.before {
        *old_confirmed = true;
        return Err(error(
            ProjectErrorCode::OperationFailed,
            "discard recovery confirmed the original Head; no discard was republished",
        ));
    }
    Err(error(
        ProjectErrorCode::RecoveryRequired,
        "Head differs from both original discard outcomes; author state retained",
    ))
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// Memory-only, current-policy observation, including uncertain publications.
    pub fn query_session_lifecycle(
        &self,
        principal: &PrincipalContext,
        project: db::ProjectId,
        expected_revision: ProjectRevision,
        expected: ProjectEditCursor,
    ) -> Result<ProjectSessionLifecycleStatus, crate::ProjectSessionPortError> {
        let fail = |code, message| {
            crate::ProjectSessionPortError::new(code, "query session lifecycle", message)
        };
        use crate::ProjectSessionErrorCode as Code;
        if project != self.state.catalog.project_id {
            return Err(fail(
                Code::InvalidTarget,
                "lifecycle query belongs to another project",
            ));
        }
        self.authorize(principal, "project.view").map_err(|e| {
            crate::ProjectSessionPortError::from_command(
                "query session lifecycle",
                e.code,
                e.message,
            )
        })?;
        if expected_revision != self.revision || expected != self.edit_cursor() {
            return Err(fail(
                Code::RevisionConflict,
                "lifecycle query baseline changed",
            ));
        }
        if let Some(reference) = &self.reference {
            let lane = reference
                .lane
                .lock()
                .map_err(|_| fail(Code::FaultedSession, "publication lane poisoned"))?;
            let unpublished = self.has_unpublished_edits() || self.has_dirty_author_copies();
            return Ok(ProjectSessionLifecycleStatus {
                project,
                published_revision: self.revision,
                cursor: expected,
                saved_through: ProjectEditCursor {
                    session: expected.session,
                    seq: self.saved_through_seq,
                },
                recovery_synced: ProjectEditCursor {
                    session: expected.session,
                    seq: self.recovery_synced_seq,
                },
                unpublished,
                fully_published: !unpublished
                    && !self.recovery_required
                    && reference.pending_count == 0
                    && !lane.occupied()
                    && !lane.uncertain(),
                save_in_flight: lane.save.is_some(),
                publication_uncertain: lane.uncertain(),
                recovery_required: self.recovery_required,
            });
        }
        let registry = saves().lock().expect("save registry lock");
        let (save_in_flight, publication_uncertain) = registry
            .get(&self.edit_session)
            .map(|f| {
                let f = f.lock().expect("save flight lock");
                (
                    f.phase != SavePhase::Uncertain,
                    matches!(f.phase, SavePhase::Uncertain | SavePhase::Reconciling),
                )
            })
            .unwrap_or_default();
        let unpublished = self.has_unpublished_edits()
            || self.has_dirty_author_copies()
            || self.saved_through_seq != self.edit_seq;
        Ok(ProjectSessionLifecycleStatus {
            project,
            published_revision: self.revision,
            cursor: expected,
            saved_through: ProjectEditCursor {
                session: expected.session,
                seq: self.saved_through_seq,
            },
            recovery_synced: ProjectEditCursor {
                session: expected.session,
                seq: self.recovery_synced_seq,
            },
            unpublished,
            fully_published: !unpublished
                && !self.recovery_required
                && !save_in_flight
                && !publication_uncertain,
            save_in_flight,
            publication_uncertain,
            recovery_required: self.recovery_required,
        })
    }

    /// Project identity is checked even for an original uncertain-request retry.
    pub fn freeze_session_discard(
        &mut self,
        request: &ProjectCommandRequest,
        project: db::ProjectId,
        expected: ProjectEditCursor,
    ) -> Result<Option<FrozenSessionSave>, Box<ProjectSessionSaveResult>> {
        let check = || {
            if !matches!(request.command, ProjectCommand::DiscardAllSessionEdits) {
                return Err(error(
                    ProjectErrorCode::InvalidRequest,
                    "discard requires its explicit lifecycle command",
                ));
            }
            if project != self.state.catalog.project_id {
                return Err(error(
                    ProjectErrorCode::InvalidTarget,
                    "discard belongs to another project",
                ));
            }
            self.authorize(&request.principal, "project.session.discard")?;
            self.authorize(&request.principal, "project.view")?;
            // Discard is project-wide. Authorize every possible before/after
            // asset before metadata/body comparison, including retired targets.
            let saved = self.published_state.as_ref().unwrap_or(&self.state);
            for asset in self
                .state
                .catalog
                .assets
                .keys()
                .chain(saved.catalog.assets.keys())
                .chain(self.state.catalog.retired_assets.keys())
                .chain(saved.catalog.retired_assets.keys())
            {
                crate::external_plan::authorize(
                    &self.state,
                    &request.principal,
                    "asset.view",
                    Some(*asset),
                )?;
            }
            Ok(())
        };
        if let Err(e) = check() {
            return Err(Box::new(self.save_failure(request, e)));
        }
        self.freeze_session_save(request, expected)
    }

    /// Observe only the original frozen operation; never create a replacement.
    pub fn freeze_session_discard_reconciliation(
        &mut self,
        request: &ProjectCommandRequest,
        project: db::ProjectId,
        expected: ProjectEditCursor,
    ) -> Result<Option<FrozenSessionSave>, Box<ProjectSessionSaveResult>> {
        let original = saves()
            .lock()
            .expect("save registry lock")
            .get(&self.edit_session)
            .cloned();
        let matches = original.as_ref().is_some_and(|flight| {
            let flight = flight.lock().expect("save flight lock");
            matches!(
                flight.request.command,
                ProjectCommand::DiscardAllSessionEdits
            ) && flight.request == *request
                && flight.cursor == expected
        });
        if !matches {
            return Err(Box::new(self.save_failure(
                request,
                error(
                    ProjectErrorCode::RecoveryRequired,
                    "original frozen discard request is unavailable; no replacement was created",
                ),
            )));
        }
        self.freeze_session_discard(request, project, expected)
    }

    pub fn complete_session_discard(
        &mut self,
        completed: CompletedSessionSave,
        from: ProjectEditCursor,
    ) -> ProjectSessionDiscardResult {
        let command = self.complete_session_save(completed).command;
        ProjectSessionDiscardResult {
            command,
            from,
            to: self.edit_cursor(),
        }
    }

    pub async fn discard_all_in_session(
        &mut self,
        request: &ProjectCommandRequest,
        project: db::ProjectId,
        expected: ProjectEditCursor,
    ) -> ProjectSessionDiscardResult {
        match self.freeze_session_discard(request, project, expected) {
            Err(result) => ProjectSessionDiscardResult {
                command: result.command,
                from: expected,
                to: self.edit_cursor(),
            },
            Ok(None) => unreachable!("discard always freezes or returns validated result"),
            Ok(Some(frozen)) => {
                let completed = frozen.publish(&self.storage).await;
                self.complete_session_discard(completed, expected)
            }
        }
    }

    pub(super) async fn prepare_discard_candidate(
        &self,
        request: &ProjectCommandRequest,
    ) -> Result<PreparedSessionSave, ProjectCommandError> {
        self.authorize(&request.principal, "project.session.discard")?;
        self.authorize(&request.principal, "project.view")?;
        self.check_review_body_budget(&self.state)?;
        let published = self.published_state.as_ref().unwrap_or(&self.state).clone();
        self.check_review_body_budget(&published)?;
        if published.catalog.policies != self.state.catalog.policies {
            return Err(error(
                ProjectErrorCode::RevisionConflict,
                "discard saved and current policy authority differ",
            ));
        }
        let mut candidate = published.clone();
        // A partial Document save can durably retain unrelated dirty bodies in
        // ordinary refs. Saved revisions, never those author bytes, survive discard.
        let retired_initials: BTreeSet<_> = candidate
            .tombstones
            .iter()
            .flat_map(|t| t.working_copies.iter())
            .filter_map(|(asset, copy)| {
                (copy.dirty
                    && candidate
                        .catalog
                        .retired_assets
                        .get(asset)
                        .is_some_and(|a| a.current_revision.is_none()))
                .then_some(*asset)
            })
            .collect();
        candidate.working_copies.retain(|_, c| !c.dirty);
        for tombstone in &mut candidate.tombstones {
            tombstone.working_copies.retain(|_, c| !c.dirty);
        }
        let assets: BTreeSet<_> = self
            .state
            .catalog
            .assets
            .keys()
            .chain(candidate.catalog.assets.keys())
            .chain(
                self.state
                    .tombstones
                    .iter()
                    .flat_map(|t| t.working_copies.keys()),
            )
            .chain(
                candidate
                    .tombstones
                    .iter()
                    .flat_map(|t| t.working_copies.keys()),
            )
            .chain(retired_initials.iter())
            .copied()
            .collect();
        if assets.len() > MAX_DISCARD_NODES {
            return Err(budget());
        }
        for asset in &assets {
            crate::external_plan::authorize(
                &self.state,
                &request.principal,
                "asset.view",
                Some(*asset),
            )?;
        }
        // Freeze initial documents exactly once when the Published Catalog names
        // an asset without a saved version; future reads must not reallocate IDs.
        for asset in &assets {
            if candidate
                .catalog
                .assets
                .get(asset)
                .is_some_and(|a| a.current_revision.is_none())
                && !candidate.working_copies.contains_key(asset)
            {
                let record = &candidate.catalog.assets[asset];
                if let Some(adapter) = self
                    .domain_adapters
                    .iter()
                    .find(|a| a.supports(&record.kind))
                {
                    let bytes = adapter.create_document(*asset)?;
                    adapter.validate_document(&bytes)?;
                    candidate.working_copies.insert(
                        *asset,
                        crate::ProjectWorkingCopy {
                            domain: adapter.domain().to_string(),
                            revision: 0,
                            bytes: bytes.into(),
                            dirty: false,
                        },
                    );
                }
            }
        }
        for asset in retired_initials {
            let record = &candidate.catalog.retired_assets[&asset];
            if let Some(adapter) = self
                .domain_adapters
                .iter()
                .find(|a| a.supports(&record.kind))
            {
                let bytes = adapter.create_document(asset)?;
                adapter.validate_document(&bytes)?;
                let tombstone = candidate
                    .tombstones
                    .iter_mut()
                    .find(|t| t.assets.contains(&asset))
                    .expect("retired author owner");
                tombstone.working_copies.insert(
                    asset,
                    crate::ProjectWorkingCopy {
                        domain: adapter.domain().to_string(),
                        revision: 0,
                        bytes: bytes.into(),
                        dirty: false,
                    },
                );
            }
        }
        self.check_review_body_budget(&candidate)?;
        candidate.validate().map_err(operation_error)?;
        self.validate_entrypoint_transition(&self.state, &candidate)?;
        let evidence = self
            .validate_candidate_relations(
                &request.principal,
                &candidate,
                &BTreeMap::new(),
                &OperationContext::default().with_budget(MAX_DISCARD_BYTES as u64),
            )
            .await?;
        for asset in &evidence.assets {
            crate::external_plan::authorize(
                &self.state,
                &request.principal,
                "asset.view",
                Some(*asset),
            )?;
        }
        super::super::bounded_json(&self.state.catalog, 64 * 1024 * 1024)?;
        super::super::bounded_json(&candidate.catalog, 64 * 1024 * 1024)?;
        // Retired author bodies are still owned by tombstones. A read-only
        // temporary projection exposes that archived source closure to the same
        // domain reader; it is never installed or serialized as project state.
        let before_retired = retired_projection(&self.state)?;
        let after_retired = retired_projection(&candidate)?;
        let mut forward = metadata_diff(&self.state, &candidate);
        let mut remaining_diff = MAX_DISCARD_DIFF_BYTES
            .checked_sub(super::super::bounded_json(&forward, MAX_DISCARD_DIFF_BYTES)?.len())
            .ok_or_else(budget)?;
        let mut remaining = MAX_DISCARD_BYTES;
        let mut remaining_nodes = MAX_DISCARD_NODES;
        for asset in assets {
            let before = self
                .state
                .catalog
                .assets
                .get(&asset)
                .or_else(|| self.state.catalog.retired_assets.get(&asset));
            let after = candidate
                .catalog
                .assets
                .get(&asset)
                .or_else(|| candidate.catalog.retired_assets.get(&asset));
            let kind = after.or(before).expect("asset union").kind.clone();
            let body_changed = before.is_none() != after.is_none()
                || before.and_then(|a| a.current_revision)
                    != after.and_then(|a| a.current_revision)
                || author_copy(&self.state, asset) != author_copy(&candidate, asset);
            if body_changed
                && let Some(adapter) = self.domain_adapters.iter().find(|a| a.supports(&kind))
            {
                let mut old = self
                    .discard_snapshot(
                        if self.state.catalog.assets.contains_key(&asset) {
                            &self.state
                        } else {
                            &before_retired
                        },
                        &request.principal,
                        asset,
                        adapter.as_ref(),
                        &mut remaining,
                        &mut remaining_nodes,
                    )
                    .await?;
                let mut new = self
                    .discard_snapshot(
                        if candidate.catalog.assets.contains_key(&asset) {
                            &candidate
                        } else {
                            &after_retired
                        },
                        &request.principal,
                        asset,
                        adapter.as_ref(),
                        &mut remaining,
                        &mut remaining_nodes,
                    )
                    .await?;
                if old.is_none() {
                    old = new.as_ref().map(empty_snapshot);
                }
                if new.is_none() {
                    new = old.as_ref().map(empty_snapshot);
                }
                let (old, new) = (
                    old.expect("domain before/after"),
                    new.expect("domain before/after"),
                );
                let diff = diff_complete_snapshots(&old, &new).map_err(encode_error)?;
                if !diff.changes.is_empty()
                    || author_copy(&self.state, asset) != author_copy(&candidate, asset)
                {
                    push_change(
                        &mut forward,
                        &mut remaining_diff,
                        ProjectChange::Semantic {
                            asset,
                            diff,
                            before_author_revision: before
                                .map(|_| author_copy(&self.state, asset).map_or(0, |c| c.revision)),
                            after_author_revision: after
                                .map(|_| author_copy(&candidate, asset).map_or(0, |c| c.revision)),
                        },
                    )?;
                }
            }
            if author_copy(&self.state, asset) != author_copy(&candidate, asset) {
                push_change(
                    &mut forward,
                    &mut remaining_diff,
                    ProjectChange::WorkingCopyChanged {
                        asset,
                        dirty: false,
                    },
                )?;
            }
        }
        super::super::bounded_json(&forward, MAX_DISCARD_DIFF_BYTES)?;
        let mut objects = BTreeMap::new();
        let mut object_bytes = 0u64;
        for blob in candidate.catalog.revisions.values().flat_map(|r| &r.blobs) {
            if let Some(len) = objects.insert(blob.blob, blob.len) {
                if len != blob.len {
                    return Err(error(
                        ProjectErrorCode::InvalidRequest,
                        "discard saved blob has inconsistent length",
                    ));
                }
            } else {
                object_bytes = object_bytes
                    .checked_add(blob.len)
                    .filter(|n| *n <= MAX_DISCARD_BYTES as u64)
                    .ok_or_else(budget)?;
            }
        }
        if objects.len() > MAX_DISCARD_NODES {
            return Err(budget());
        }
        let mut images = BTreeMap::new();
        if let Some(hash) = published.catalog.project_manifest_hash {
            images.insert("project.json".into(), Some(hash));
        }
        for asset in published.catalog.assets.values() {
            let hash = asset
                .current_revision
                .and_then(|r| published.catalog.revisions.get(&r))
                .and_then(|r| r.blobs.iter().find(|b| b.role == "content"))
                .map(|b| b.blob);
            images.insert(format!("Content/{}", asset.path.as_str()), hash);
        }
        verify_discard_images(&self.storage, &images)
            .await
            .map_err(|e| persistence_error(e.into()))?;
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        let (before, image, stored_catalog, stored_session) = publisher
            .load_state_with_head_image()
            .await
            .map_err(|e| persistence_error(e.into()))?
            .ok_or_else(|| {
                error(
                    ProjectErrorCode::RecoveryRequired,
                    "discard original Head is missing",
                )
            })?;
        let original_image = self
            .last_publication
            .as_ref()
            .and_then(|r| r.head_storage_image)
            .ok_or_else(|| {
                error(
                    ProjectErrorCode::RecoveryRequired,
                    "discard requires original Head image witness",
                )
            })?;
        if db::BlobId::for_bytes(&image) != original_image
            || before.generation != self.revision.value()
            || serde_json::from_slice::<db::ResourceCatalog>(&stored_catalog)
                .map_err(encode_error)?
                != published.catalog
            || !crate::session_refs::matches(&stored_session, &published, self.revision)
                .map_err(|e| persistence_error(e.into()))?
        {
            return Err(error(
                ProjectErrorCode::RecoveryRequired,
                "discard original Head changed",
            ));
        }
        let next_revision = self.next_revision()?;
        let next_cursor = ProjectEditCursor {
            session: SystemIdGenerator.generate(),
            seq: 0,
        };
        // Encode the COMPLETE actual receipt before publishing, not only each
        // individual diff. Reserved space covers the bounded cleanup diagnostic.
        let preflight = ProjectSessionDiscardResult {
            command: self.applied(request, next_revision, forward.clone(), Default::default()),
            from: self.edit_cursor(),
            to: next_cursor,
        };
        super::super::bounded_json(
            &preflight,
            PROJECT_SESSION_DISCARD_MAX_RECEIPT_BYTES - 32 * 1024,
        )?;
        super::super::bounded_json(&candidate.catalog, 64 * 1024 * 1024)?;
        let catalog = crate::publication::readable_json_bytes(&candidate.catalog)
            .map_err(|e| persistence_error(e.into()))?;
        let session =
            crate::session_refs::persist_readable(&self.storage, &candidate, next_revision)
                .await
                .map_err(|e| persistence_error(e.into()))?;
        let after = crate::publication::ProjectHead {
            schema_version: before.schema_version,
            generation: next_revision.value(),
            commit_id: SystemIdGenerator.generate(),
            parent_hash: Some(db::BlobId::for_bytes(
                &serde_json::to_vec(&before).map_err(encode_error)?,
            )),
            catalog_hash: db::BlobId::for_bytes(&catalog),
            session_hash: db::BlobId::for_bytes(&session),
        };
        let checkpoint = ProjectChangeSet::from_states(
            self.ids.clone().generate(),
            &request.label,
            None,
            &self.state,
            &self.state,
            Vec::new(),
            Vec::new(),
            "project.session.discard",
            Default::default(),
        );
        Ok(PreparedSessionSave {
            published,
            author: self.state.clone(),
            candidate,
            revision: self.revision,
            next_revision,
            forward,
            evidence,
            history: self.history.clone(),
            checkpoint,
            settings_only: false,
            discard: Some(DiscardPublication {
                before,
                after,
                catalog,
                session,
                objects,
                images,
                next_cursor,
                epoch: self.state_epoch,
                policy_generation: self.entrypoint_policy_generation,
                adapter_count: self.domain_adapters.len(),
            }),
            saved_through: 0,
            accepted_ids: Default::default(),
        })
    }

    async fn discard_snapshot(
        &self,
        state: &ProjectResourceState,
        principal: &PrincipalContext,
        asset: AssetId,
        adapter: &dyn ProjectDomainAdapter,
        remaining: &mut usize,
        remaining_nodes: &mut usize,
    ) -> Result<Option<SemanticSnapshot>, ProjectCommandError> {
        if !state.catalog.assets.contains_key(&asset) {
            return Ok(None);
        }
        let context =
            OperationContext::default().with_budget((*remaining).min(64 * 1024 * 1024) as u64);
        if let Some((registered, copy, root)) = crate::domain_query::working_query_source(
            state,
            principal,
            &self.domain_adapters,
            asset,
        )? && std::ptr::eq(adapter, registered)
        {
            let bound = copy.bytes.size_upper_bound();
            if bound > *remaining {
                return Err(budget());
            }
            let mut job = crate::reference_format::Budget::cold();
            crate::domain_preparation::prepare_environment(registered, &mut job)?;
            if let Some((mut snapshot, total)) = registered.query_working_page(
                state.catalog.project_id,
                asset,
                copy.revision,
                root,
                &Default::default(),
                0,
                *remaining_nodes,
                None,
                &mut crate::domain_preparation::Sink(&mut job),
            )? {
                if snapshot.nodes.len() != total
                    || total > *remaining_nodes
                    || total > MAX_DISCARD_NODES
                    || snapshot.next_cursor.is_some()
                    || snapshot.scope.is_some()
                    || snapshot.revision != copy.revision
                    || snapshot.domain != registered.domain()
                {
                    return Err(budget());
                }
                let left = remaining.checked_sub(bound).ok_or_else(budget)?;
                let bytes = super::super::bounded_json(&snapshot, left.min(MAX_DISCARD_BYTES))?;
                *remaining = left.checked_sub(bytes.len()).ok_or_else(budget)?;
                *remaining_nodes -= total;
                snapshot.canonicalize();
                return Ok(Some(snapshot));
            }
        }
        let mut job = crate::reference_format::Budget::cold();
        if let Some(runtime) = self.reference_runtime() {
            job.bind_pack(&runtime.head.head)?;
        }
        let document = crate::domain_query::read_document_in_job(
            &self.storage,
            state,
            principal,
            &self.domain_adapters,
            asset,
            &context,
            &mut job,
        )
        .await?;
        *remaining = remaining
            .checked_sub(document.bytes.len())
            .ok_or_else(budget)?;
        let sources = crate::domain_relations::resolve_query_sources_with_budget(
            &self.storage,
            state,
            principal,
            &self.domain_adapters,
            crate::domain_relations::DomainSourceDocument {
                adapter,
                asset,
                bytes: &document.bytes,
            },
            &context,
            &mut job,
        )
        .await?;
        *remaining = remaining
            .checked_sub(sources.retained_bytes())
            .ok_or_else(budget)?;
        let mut snapshot = adapter.query_snapshot_with_sources(
            state.catalog.project_id,
            asset,
            &document.bytes,
            document.revision,
            &sources,
        )?;
        *remaining_nodes = remaining_nodes
            .checked_sub(snapshot.nodes.len())
            .ok_or_else(budget)?;
        if snapshot.nodes.len() > MAX_DISCARD_NODES
            || snapshot.next_cursor.is_some()
            || snapshot.scope.is_some()
        {
            return Err(budget());
        }
        let bytes = super::super::bounded_json(&snapshot, (*remaining).min(MAX_DISCARD_BYTES))?;
        *remaining = remaining.checked_sub(bytes.len()).ok_or_else(budget)?;
        snapshot.canonicalize();
        Ok(Some(snapshot))
    }
}

fn author_copy(state: &ProjectResourceState, asset: AssetId) -> Option<&crate::ProjectWorkingCopy> {
    state.working_copies.get(&asset).or_else(|| {
        state
            .tombstones
            .iter()
            .find_map(|t| t.working_copies.get(&asset))
    })
}

fn retired_projection(
    state: &ProjectResourceState,
) -> Result<ProjectResourceState, ProjectCommandError> {
    let mut projection = state.clone();
    for tombstone in &state.tombstones {
        for asset in &tombstone.assets {
            let record = state.catalog.retired_assets.get(asset).ok_or_else(|| {
                error(
                    ProjectErrorCode::InvalidTarget,
                    "retired author source record is missing",
                )
            })?;
            projection
                .catalog
                .assets
                .entry(*asset)
                .or_insert_with(|| record.clone());
            if let Some(copy) = tombstone.working_copies.get(asset) {
                projection
                    .working_copies
                    .entry(*asset)
                    .or_insert_with(|| copy.clone());
            }
        }
    }
    Ok(projection)
}

fn empty_snapshot(snapshot: &SemanticSnapshot) -> SemanticSnapshot {
    let mut empty = SemanticSnapshot::new(snapshot.domain.clone(), snapshot.revision);
    empty.schema_id.clone_from(&snapshot.schema_id);
    empty.schema_version = snapshot.schema_version;
    empty
}

fn push_change(
    changes: &mut Vec<ProjectChange>,
    remaining: &mut usize,
    change: ProjectChange,
) -> Result<(), ProjectCommandError> {
    let bytes = super::super::bounded_json(&change, *remaining)?;
    *remaining = remaining.checked_sub(bytes.len() + 1).ok_or_else(budget)?;
    changes.push(change);
    Ok(())
}

fn metadata_diff(
    before: &ProjectResourceState,
    after: &ProjectResourceState,
) -> Vec<ProjectChange> {
    let mut changes = Vec::new();
    let project = before.catalog.project_id;
    let old_settings = super::super::settings::current_settings(before);
    let new_settings = super::super::settings::current_settings(after);
    if old_settings != new_settings {
        changes.push(ProjectChange::ProjectSettingsChanged {
            before: Box::new(old_settings),
            after: Box::new(new_settings),
        });
    }
    for path in before.folders.difference(&after.folders) {
        changes.push(ProjectChange::EntryRemoved {
            target: crate::ProjectEntryRef::Folder { path: path.clone() },
        });
    }
    for path in after.folders.difference(&before.folders) {
        changes.push(ProjectChange::EntryCreated {
            entry: Box::new(crate::transaction::folder_snapshot(project, path.clone())),
        });
    }
    let assets: BTreeSet<_> = before
        .catalog
        .assets
        .keys()
        .chain(after.catalog.assets.keys())
        .copied()
        .collect();
    for asset in assets {
        let old = before.catalog.assets.get(&asset);
        let new = after.catalog.assets.get(&asset);
        match (old, new) {
            (Some(_), None) => changes.push(ProjectChange::EntryRemoved {
                target: crate::ProjectEntryRef::Asset { id: asset },
            }),
            (None, Some(new)) => changes.push(ProjectChange::EntryCreated {
                entry: Box::new(crate::transaction::asset_snapshot(project, new)),
            }),
            (Some(old), Some(new)) => {
                let a = crate::transaction::asset_snapshot(project, old);
                let b = crate::transaction::asset_snapshot(project, new);
                if old.display_name != new.display_name {
                    changes.push(ProjectChange::EntryRenamed {
                        target: a.key.clone(),
                        before: old.display_name.clone(),
                        after: new.display_name.clone(),
                    });
                }
                if a.parent != b.parent {
                    changes.push(ProjectChange::EntryMoved {
                        target: a.key,
                        before_parent: a.parent,
                        after_parent: b.parent,
                    });
                }
            }
            _ => unreachable!(),
        }
        if old.and_then(|r| r.current_revision) != new.and_then(|r| r.current_revision) {
            changes.push(ProjectChange::AssetRevisionChanged {
                asset,
                before: old.and_then(|r| r.current_revision),
                after: new.and_then(|r| r.current_revision),
            });
        }
        let dependencies = |s: &ProjectResourceState| {
            s.catalog
                .dependencies
                .iter()
                .filter(|d| d.source == asset)
                .cloned()
                .collect::<Vec<_>>()
        };
        let a = dependencies(before);
        let b = dependencies(after);
        if a != b {
            changes.push(ProjectChange::AssetDependenciesChanged {
                asset,
                before: a,
                after: b,
            });
        }
    }
    let roles: BTreeSet<_> = before
        .entrypoints
        .keys()
        .chain(after.entrypoints.keys())
        .collect();
    for role in roles {
        let a = before.entrypoints.get(role).copied();
        let b = after.entrypoints.get(role).copied();
        if a != b {
            changes.push(ProjectChange::EntrypointChanged {
                role: role.clone(),
                before: a,
                after: b,
            });
        }
    }
    for checkpoint in before
        .catalog
        .checkpoints
        .keys()
        .filter(|id| !after.catalog.checkpoints.contains_key(id))
    {
        changes.push(ProjectChange::CheckpointRemoved {
            checkpoint: *checkpoint,
        });
    }
    for checkpoint in after
        .catalog
        .checkpoints
        .keys()
        .filter(|id| !before.catalog.checkpoints.contains_key(id))
    {
        changes.push(ProjectChange::CheckpointCreated {
            checkpoint: *checkpoint,
        });
    }
    changes
}
