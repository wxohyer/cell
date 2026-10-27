//! Bounded acceptance delivery, independent of author-view projection.
use super::*;
use serde::{Deserialize, Serialize};

pub const PROJECT_SESSION_INLINE_RECEIPT_BYTES: usize = 16 * 1024;
pub const PROJECT_SESSION_CHANGE_PAGE_BYTES: usize = 8 * 1024 * 1024;
pub const PROJECT_SESSION_RESULT_ROOT_CACHE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectAcceptedAuthorRoot {
    pub asset: db::AssetId,
    pub root: crate::ProjectDocumentRootId,
    pub author_revision: u64,
    pub dirty: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectChangeSetRef {
    pub project: db::ProjectId,
    pub command_id: crate::ProjectCommandId,
    pub from: crate::ProjectEditCursor,
    pub to: crate::ProjectEditCursor,
    pub published_revision: crate::ProjectRevision,
    pub digest: db::BlobId,
    pub total_changes: usize,
    pub root_digest: db::BlobId,
    pub total_roots: usize,
    pub result_digest: db::BlobId,
    pub result_bytes: usize,
    pub diagnostic_count: usize,
}

#[cfg(feature = "memory-first-authoring")]
#[derive(Clone, Debug)]
pub(super) struct AcceptedDelivery {
    reference: ProjectChangeSetRef,
    roots: Vec<ProjectAcceptedAuthorRoot>,
    encoded_result: std::sync::Arc<Vec<u8>>,
    documents: std::collections::BTreeMap<db::AssetId, crate::ProjectWorkingCopy>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "delivery", rename_all = "snake_case")]
pub enum ProjectSessionChangeDelivery {
    Inline { changes: Vec<crate::ProjectChange> },
    Reference { reference: ProjectChangeSetRef },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectSessionEditReceipt {
    pub project: db::ProjectId,
    pub command_id: crate::ProjectCommandId,
    pub status: crate::ProjectSessionEditStatus,
    pub published_revision: crate::ProjectRevision,
    pub from: crate::ProjectEditCursor,
    pub to: crate::ProjectEditCursor,
    pub roots: Vec<ProjectAcceptedAuthorRoot>,
    pub changes: ProjectSessionChangeDelivery,
    pub history: crate::ProjectHistoryState,
    pub diagnostics: Vec<crate::ProjectDiagnostic>,
}
impl ProjectSessionEditReceipt {
    /// Verify the complete byte delivery, including diagnostics, before decoding
    /// the original accepted outcome. The reference never substitutes a new result.
    pub fn with_complete_result_bytes(
        &self,
        bytes: &[u8],
    ) -> Result<crate::ProjectSessionEditResult, crate::ProjectCommandError> {
        let ProjectSessionChangeDelivery::Reference { reference } = &self.changes else {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "receipt has no result reference",
            ));
        };
        if bytes.len() != reference.result_bytes
            || db::BlobId::for_bytes(bytes) != reference.result_digest
        {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "incomplete or mismatched accepted result bytes",
            ));
        }
        let result: crate::ProjectSessionEditResult =
            serde_json::from_slice(bytes).map_err(|error| {
                crate::ProjectCommandError::new(
                    crate::ProjectErrorCode::InvalidRequest,
                    error.to_string(),
                )
            })?;
        if result.command_id != self.command_id
            || result.status != self.status
            || result.from != self.from
            || result.to != self.to
            || result.published_revision != self.published_revision
            || result.history != self.history
        {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "accepted result identity mismatch",
            ));
        }
        Ok(result)
    }

    /// Construct the legacy complete result only after the exact delivery has
    /// been reassembled. This cannot turn a missing page into an empty Diff.
    pub fn with_complete_changes(
        self,
        changes: Vec<crate::ProjectChange>,
    ) -> Result<crate::ProjectSessionEditResult, crate::ProjectCommandError> {
        let valid = match &self.changes {
            ProjectSessionChangeDelivery::Inline { changes: expected } => expected == &changes,
            ProjectSessionChangeDelivery::Reference { reference } => {
                reference.diagnostic_count == 0
                    && reference.total_changes == changes.len()
                    && serde_json::to_vec(&changes)
                        .map(|bytes| db::BlobId::for_bytes(&bytes) == reference.digest)
                        .unwrap_or(false)
            }
        };
        if !valid {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "incomplete or mismatched accepted change delivery",
            ));
        }
        Ok(crate::ProjectSessionEditResult {
            command_id: self.command_id,
            status: self.status,
            published_revision: self.published_revision,
            from: self.from,
            to: self.to,
            changes,
            history: self.history,
            diagnostics: self.diagnostics,
        })
    }

    /// Legacy consumers can keep their complete inline-diff code while migrating
    /// to bounded delivery. A reference must be fetched explicitly, never truncated.
    pub fn into_inline_result(self) -> Result<crate::ProjectSessionEditResult, Self> {
        let ProjectSessionChangeDelivery::Inline { .. } = &self.changes else {
            return Err(self);
        };
        let ProjectSessionChangeDelivery::Inline { changes } = self.changes else {
            unreachable!()
        };
        Ok(crate::ProjectSessionEditResult {
            command_id: self.command_id,
            status: self.status,
            published_revision: self.published_revision,
            from: self.from,
            to: self.to,
            changes,
            history: self.history,
            diagnostics: self.diagnostics,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectSessionChangePage {
    pub reference: ProjectChangeSetRef,
    pub offset: usize,
    pub next_offset: usize,
    pub complete: bool,
    pub changes: Vec<crate::ProjectChange>,
    pub roots: Vec<ProjectAcceptedAuthorRoot>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectSessionResultBytePage {
    pub reference: ProjectChangeSetRef,
    pub offset: usize,
    pub next_offset: usize,
    pub complete: bool,
    pub bytes: Vec<u8>,
}

#[cfg(feature = "memory-first-authoring")]
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) fn freeze_session_delivery_reference(
        &mut self,
        result: &crate::ProjectSessionEditResult,
    ) {
        if self.edit_delivery_refs.contains_key(&result.command_id) {
            return;
        }
        let roots = result
            .changes
            .iter()
            .filter_map(|change| {
                let crate::ProjectChange::WorkingCopyChanged { asset, .. } = change else {
                    return None;
                };
                let copy = self.state.working_copies.get(asset)?;
                Some(ProjectAcceptedAuthorRoot {
                    asset: *asset,
                    root: copy.bytes.root_identity(),
                    author_revision: copy.revision,
                    dirty: copy.dirty,
                })
            })
            .collect::<Vec<_>>();
        let encoded = serde_json::to_vec(&result.changes).expect("serializable Project changes");
        let root_bytes = serde_json::to_vec(&roots).expect("serializable Project root metadata");
        let encoded_result =
            std::sync::Arc::new(serde_json::to_vec(result).expect("serializable Project result"));
        let reference = ProjectChangeSetRef {
            project: self.state.catalog.project_id,
            command_id: result.command_id,
            from: result.from,
            to: result.to,
            published_revision: result.published_revision,
            digest: db::BlobId::for_bytes(&encoded),
            total_changes: result.changes.len(),
            root_digest: db::BlobId::for_bytes(&root_bytes),
            total_roots: roots.len(),
            result_digest: db::BlobId::for_bytes(&encoded_result),
            result_bytes: encoded_result.len(),
            diagnostic_count: result.diagnostics.len(),
        };
        let documents = roots
            .iter()
            .filter_map(|root| {
                self.state
                    .working_copies
                    .get(&root.asset)
                    .map(|copy| (root.asset, copy.clone()))
            })
            .collect();
        self.edit_delivery_refs.insert(
            result.command_id,
            AcceptedDelivery {
                reference,
                roots,
                encoded_result,
                documents,
            },
        );
    }

    /// Conservatively count logical bounds without materialization. Shared
    /// subroots may be counted more than once; this bounds only additional result
    /// root holds, not independently issued leases or authoritative history.
    pub(super) fn prune_retained_result_documents(&mut self) {
        let cost = |delivery: &AcceptedDelivery| {
            delivery
                .documents
                .values()
                .map(|copy| copy.bytes.size_upper_bound())
                .fold(0usize, usize::saturating_add)
        };
        let mut retained = self
            .edit_delivery_refs
            .values()
            .map(cost)
            .fold(0usize, usize::saturating_add);
        for command in &self.edit_receipt_order {
            if retained <= PROJECT_SESSION_RESULT_ROOT_CACHE_BYTES {
                break;
            }
            if let Some(delivery) = self.edit_delivery_refs.get_mut(command) {
                retained = retained.saturating_sub(cost(delivery));
                delivery.documents.clear();
            }
        }
    }

    /// Recover the exact accepted root for delayed view delivery. This is a
    /// read-only result lookup; it never substitutes the latest author body.
    pub(super) fn retained_result_author_image(
        &self,
        principal: &cell_permission::PrincipalContext,
        project: db::ProjectId,
        asset: db::AssetId,
        published: crate::ProjectRevision,
        cursor: crate::ProjectEditCursor,
        max_bytes: u64,
    ) -> Result<crate::ProjectSessionAuthorImage, crate::ProjectSessionPortError> {
        use crate::ProjectSessionErrorCode as Code;
        let fail = |code, message| {
            crate::ProjectSessionPortError::new(code, "read accepted author root", message)
        };
        let delivery = self
            .edit_delivery_refs
            .values()
            .find(|delivery| {
                delivery.reference.project == project
                    && delivery.reference.to == cursor
                    && delivery.reference.published_revision == published
                    && delivery.documents.contains_key(&asset)
            })
            .ok_or_else(|| {
                fail(
                    Code::RevisionConflict,
                    "exact accepted author root is no longer retained",
                )
            })?;
        let (request, result, _) = self
            .edit_receipts
            .get(&delivery.reference.command_id)
            .ok_or_else(|| {
                fail(
                    Code::RevisionConflict,
                    "original accepted result is no longer retained",
                )
            })?;
        if request.command.principal != *principal {
            return Err(fail(
                Code::PermissionDenied,
                "accepted root belongs to another principal",
            ));
        }
        self.authorize_session_result_changes(principal, &result.changes)
            .map_err(|error| {
                crate::ProjectSessionPortError::from_command(
                    "read accepted author root",
                    error.code,
                    error.message,
                )
            })?;
        let document = &delivery.documents[&asset];
        if document.bytes.size_upper_bound() as u64 > max_bytes {
            return Err(fail(
                Code::BudgetExceeded,
                "accepted author root exceeds retained byte budget",
            ));
        }
        Ok(crate::ProjectSessionAuthorImage {
            project,
            asset,
            published_revision: published,
            cursor,
            document: self
                .import_author_view(asset, document.clone())
                .map_err(|error| {
                    crate::ProjectSessionPortError::from_command(
                        "read accepted author root",
                        error.code,
                        error.message,
                    )
                })?,
        })
    }

    pub(super) fn authorize_session_result_changes(
        &self,
        principal: &cell_permission::PrincipalContext,
        changes: &[crate::ProjectChange],
    ) -> Result<(), crate::ProjectCommandError> {
        self.authorize(principal, "project.view")?;
        let mut assets = std::collections::BTreeSet::new();
        for change in changes {
            match change {
                ProjectChange::EntryCreated { entry } => {
                    if let crate::ProjectEntryRef::Asset { id } = &entry.key {
                        assets.insert(*id);
                    }
                }
                ProjectChange::EntryRemoved { target }
                | ProjectChange::EntryRenamed { target, .. }
                | ProjectChange::EntryMoved { target, .. } => {
                    if let crate::ProjectEntryRef::Asset { id } = target {
                        assets.insert(*id);
                    }
                }
                ProjectChange::AssetRevisionChanged { asset, .. }
                | ProjectChange::Semantic { asset, .. }
                | ProjectChange::WorkingCopyChanged { asset, .. } => {
                    assets.insert(*asset);
                }
                ProjectChange::AssetDependenciesChanged {
                    asset,
                    before,
                    after,
                } => {
                    assets.insert(*asset);
                    for edge in before.iter().chain(after) {
                        assets.insert(edge.source);
                        assets.insert(edge.target);
                    }
                }
                ProjectChange::EntrypointChanged { before, after, .. } => {
                    assets.extend(before);
                    assets.extend(after);
                }
                _ => {}
            }
        }
        if assets.len() > 4096
            || assets
                .len()
                .checked_add(1)
                .and_then(|n| n.checked_mul(self.state.catalog.policies.rules().count()))
                .is_none_or(|n| n > 4_000_000)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "prepared author outcome authorization exceeds budget",
            ));
        }
        super::asset_query::bounded_json(&self.state.catalog.policies, 4 * 1024 * 1024)?;
        for asset in assets {
            crate::external_plan::authorize(&self.state, principal, "asset.view", Some(asset))?;
        }
        Ok(())
    }

    pub async fn accept_in_session_receipt(
        &mut self,
        request: &crate::ProjectSessionEditRequest,
    ) -> ProjectSessionEditReceipt {
        let result = self.accept_in_session(request).await;
        self.compact_session_edit_result(result)
    }

    pub(crate) fn compact_session_edit_result(
        &mut self,
        result: crate::ProjectSessionEditResult,
    ) -> ProjectSessionEditReceipt {
        let read_denied =
            self.edit_receipts
                .get(&result.command_id)
                .is_some_and(|(request, _, _)| {
                    self.authorize_session_result_changes(
                        &request.command.principal,
                        &result.changes,
                    )
                    .is_err()
                });
        let roots = self
            .edit_delivery_refs
            .get(&result.command_id)
            .map(|delivery| delivery.roots.clone())
            .unwrap_or_default();
        let mut receipt = ProjectSessionEditReceipt {
            project: self.state.catalog.project_id,
            command_id: result.command_id,
            status: result.status,
            published_revision: result.published_revision,
            from: result.from,
            to: result.to,
            roots: roots.clone(),
            changes: ProjectSessionChangeDelivery::Inline {
                changes: result.changes,
            },
            history: result.history,
            diagnostics: result.diagnostics,
        };
        // Bounded serialization stops at the inline limit; the complete result
        // already resides in the original bounded Session outcome registry.
        if read_denied
            || super::bounded_json(&receipt, PROJECT_SESSION_INLINE_RECEIPT_BYTES).is_err()
        {
            if let Some(delivery) = self.edit_delivery_refs.get(&result.command_id) {
                receipt.roots.clear();
                receipt.diagnostics.clear();
                receipt.changes = ProjectSessionChangeDelivery::Reference {
                    reference: delivery.reference.clone(),
                };
            }
        }
        debug_assert!(
            receipt.status != crate::ProjectSessionEditStatus::AcceptedInSession
                || super::bounded_json(&receipt, PROJECT_SESSION_INLINE_RECEIPT_BYTES).is_ok(),
            "accepted reference receipt exceeds fixed metadata budget"
        );
        receipt
    }

    /// Exact byte pagination also handles a single semantic change or diagnostic
    /// larger than the typed page limit. UTF-8/JSON decoding occurs after complete
    /// digest verification, never per byte page.
    pub fn session_edit_result_byte_page(
        &self,
        principal: &cell_permission::PrincipalContext,
        reference: &ProjectChangeSetRef,
        offset: usize,
        limit: usize,
        max_bytes: usize,
    ) -> Result<ProjectSessionResultBytePage, crate::ProjectSessionPortError> {
        use crate::ProjectSessionErrorCode as Code;
        let fail = |code, message| {
            crate::ProjectSessionPortError::new(code, "read session result byte page", message)
        };
        if max_bytes == 0 || max_bytes > PROJECT_SESSION_CHANGE_PAGE_BYTES || limit == 0 {
            return Err(fail(
                Code::BudgetExceeded,
                "invalid result byte page budget",
            ));
        }
        self.authorize(principal, "project.view").map_err(|error| {
            crate::ProjectSessionPortError::from_command(
                "read session result details",
                error.code,
                error.message,
            )
        })?;
        if reference.project != self.state.catalog.project_id {
            return Err(fail(
                Code::InvalidRequest,
                "result reference project mismatch",
            ));
        }
        if let Some(runtime) = &self.reference {
            if let Some(fact) = runtime.result_facts.get(&reference.command_id) {
                if fact.wal_sequence < runtime.expired_result_snapshots_through
                    || !self.edit_receipts.contains_key(&reference.command_id)
                {
                    return Err(fail(
                        Code::ResultDetailsExpired,
                        "original command settled; result details expired; never retry",
                    ));
                }
            }
        }
        let Some((request, result, _)) = self.edit_receipts.get(&reference.command_id) else {
            return Err(fail(
                Code::RevisionConflict,
                "original Session result is no longer retained",
            ));
        };
        let Some(delivery) = self.edit_delivery_refs.get(&reference.command_id) else {
            return Err(fail(
                Code::RevisionConflict,
                "original Session result reference is no longer retained",
            ));
        };
        if &delivery.reference != reference
            || request.command.principal != *principal
            || reference.project != self.state.catalog.project_id
        {
            return Err(fail(
                Code::RevisionConflict,
                "result reference does not match the original accepted result",
            ));
        }
        self.authorize_session_result_changes(principal, &result.changes)
            .map_err(|error| {
                crate::ProjectSessionPortError::from_command(
                    "read session result byte page",
                    error.code,
                    error.message,
                )
            })?;
        if offset > delivery.encoded_result.len() {
            return Err(fail(
                Code::InvalidRequest,
                "result byte page offset outside result",
            ));
        }
        // JSON encodes each u8 as at most four characters including its comma.
        // Bound the complete response, not just the raw chunk.
        let shell = ProjectSessionResultBytePage {
            reference: reference.clone(),
            offset,
            next_offset: offset,
            complete: offset == delivery.encoded_result.len(),
            bytes: Vec::new(),
        };
        let overhead = serde_json::to_vec(&shell)
            .map_err(|_| fail(Code::InvalidRequest, "result page metadata cannot encode"))?
            .len();
        let capacity = max_bytes.saturating_sub(overhead.saturating_add(64)) / 4;
        let end = offset
            .saturating_add(limit.min(capacity))
            .min(delivery.encoded_result.len());
        if end == offset && offset != delivery.encoded_result.len() {
            return Err(fail(
                Code::BudgetExceeded,
                "result page budget cannot fit one byte",
            ));
        }
        let page = ProjectSessionResultBytePage {
            reference: reference.clone(),
            offset,
            next_offset: end,
            complete: end == delivery.encoded_result.len(),
            bytes: delivery.encoded_result[offset..end].to_vec(),
        };
        super::bounded_json(&page, max_bytes).map_err(|error| {
            crate::ProjectSessionPortError::from_command(
                "read session result byte page",
                error.code,
                error.message,
            )
        })?;
        Ok(page)
    }

    /// Read the exact retained result under the original request principal and
    /// current read permissions. Eviction/lifecycle changes fail explicitly.
    pub fn session_edit_change_page(
        &self,
        principal: &cell_permission::PrincipalContext,
        reference: &ProjectChangeSetRef,
        offset: usize,
        limit: usize,
        max_bytes: usize,
    ) -> Result<ProjectSessionChangePage, crate::ProjectSessionPortError> {
        let fail = |code, message| {
            crate::ProjectSessionPortError::new(code, "read session change page", message)
        };
        use crate::ProjectSessionErrorCode as Code;
        if max_bytes == 0
            || max_bytes > PROJECT_SESSION_CHANGE_PAGE_BYTES
            || limit == 0
            || limit > 4096
        {
            return Err(fail(Code::BudgetExceeded, "invalid change page budget"));
        }
        self.authorize(principal, "project.view").map_err(|error| {
            crate::ProjectSessionPortError::from_command(
                "read session result details",
                error.code,
                error.message,
            )
        })?;
        if reference.project != self.state.catalog.project_id {
            return Err(fail(
                Code::InvalidRequest,
                "result reference project mismatch",
            ));
        }
        if let Some(runtime) = &self.reference {
            if let Some(fact) = runtime.result_facts.get(&reference.command_id) {
                if fact.wal_sequence < runtime.expired_result_snapshots_through
                    || !self.edit_receipts.contains_key(&reference.command_id)
                {
                    return Err(fail(
                        Code::ResultDetailsExpired,
                        "original command settled; result details expired; never retry",
                    ));
                }
            }
        }
        let Some((request, result, _)) = self.edit_receipts.get(&reference.command_id) else {
            return Err(fail(
                Code::RevisionConflict,
                "original Session result is no longer retained",
            ));
        };
        if self
            .edit_delivery_refs
            .get(&reference.command_id)
            .map(|delivery| &delivery.reference)
            != Some(reference)
            || request.command.principal != *principal
            || reference.project != self.state.catalog.project_id
            || result.from != reference.from
            || result.to != reference.to
        {
            return Err(fail(
                Code::RevisionConflict,
                "change reference does not match the original accepted result",
            ));
        }
        self.authorize_session_result_changes(principal, &result.changes)
            .map_err(|error| {
                crate::ProjectSessionPortError::from_command(
                    "read session change page",
                    error.code,
                    error.message,
                )
            })?;
        if offset > result.changes.len() {
            return Err(fail(
                Code::InvalidRequest,
                "change page offset outside result",
            ));
        }
        let end = offset.saturating_add(limit).min(result.changes.len());
        let mut page = ProjectSessionChangePage {
            reference: reference.clone(),
            offset,
            next_offset: offset,
            complete: offset == result.changes.len(),
            changes: Vec::new(),
            roots: Vec::new(),
        };
        for change in &result.changes[offset..end] {
            let roots_before = page.roots.len();
            if let crate::ProjectChange::WorkingCopyChanged { asset, .. } = change {
                if let Some(root) = self
                    .edit_delivery_refs
                    .get(&reference.command_id)
                    .and_then(|delivery| delivery.roots.iter().find(|root| root.asset == *asset))
                {
                    page.roots.push(root.clone());
                }
            }
            page.changes.push(change.clone());
            page.next_offset += 1;
            page.complete = page.next_offset == result.changes.len();
            if super::bounded_json(&page, max_bytes).is_err() {
                page.changes.pop();
                page.roots.truncate(roots_before);
                page.next_offset -= 1;
                page.complete = false;
                if page.changes.is_empty() {
                    return Err(fail(
                        Code::BudgetExceeded,
                        "one complete change exceeds page budget",
                    ));
                }
                break;
            }
        }
        super::bounded_json(&page, max_bytes).map_err(|error| {
            crate::ProjectSessionPortError::from_command(
                "read session change page",
                error.code,
                error.message,
            )
        })?;
        Ok(page)
    }
}
