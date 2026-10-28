//! Candidate validation shared by preparation, publication, and history moves.
use super::*;
use cell_storage::OperationContext;
use db::{BlobId, ReversibleOperation};
use std::collections::BTreeMap;

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) async fn complete_domain_relations(
        &self,
        principal: &PrincipalContext,
        mut change: ProjectChangeSet,
        context: &OperationContext,
    ) -> Result<ProjectChangeSet, ProjectCommandError> {
        self.validate_entrypoint_change(principal, &change)?;
        if !self
            .domain_adapters
            .iter()
            .any(|adapter| adapter.validates_relations())
        {
            return Ok(change);
        }
        // Apply the same complete operation list as publication, without touching history or IDs.
        let mut candidate = self.state.clone();
        change.clone().apply(&mut candidate).map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
        })?;
        candidate.validate().map_err(operation_error)?;
        let evidence = self
            .validate_candidate_relations(principal, &candidate, &change.new_objects(), context)
            .await?;
        change = change.with_source_reads(&candidate.catalog, evidence.assets.iter().copied());
        change.relation_evidence = evidence;
        Ok(change)
    }

    pub(super) async fn validate_candidate_relations(
        &self,
        principal: &PrincipalContext,
        candidate: &ProjectResourceState,
        new_objects: &BTreeMap<BlobId, Vec<u8>>,
        context: &OperationContext,
    ) -> Result<crate::domain_relations::ProjectRelationEvidence, ProjectCommandError> {
        self.validate_entrypoint_transition(&self.state, candidate)?;
        if !self
            .domain_adapters
            .iter()
            .any(|adapter| adapter.validates_relations())
        {
            return Ok(Default::default());
        }
        let authority = self.read_authority_receipt().await.map_err(|e| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, e.to_string())
        })?;
        let evidence = crate::domain_relations::validate_candidate(
            &self.storage,
            candidate,
            principal,
            &self.domain_adapters,
            new_objects,
            context,
        )
        .await?;

        // A matching in-memory saved image may supply parsing bytes, but cannot conceal a
        // missing/corrupted immutable object. New candidate objects do not exist in storage yet.
        let existing: BTreeMap<_, _> = self
            .state
            .catalog
            .revisions
            .values()
            .flat_map(|revision| &revision.blobs)
            .filter_map(|blob| {
                evidence
                    .objects
                    .get(&blob.blob)
                    .map(|len| (blob.blob, *len))
            })
            .collect();
        crate::domain_relations::verify_stored_objects(&self.storage, &existing, context).await?;
        let after = self.read_authority_receipt().await.map_err(|e| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, e.to_string())
        })?;
        if !authority.same_source(&after) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "source changed during domain relation validation",
            ));
        }
        Ok(evidence)
    }

    pub(crate) async fn validate_resource_document(
        &self,
        state: &ProjectResourceState,
        asset: db::AssetId,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        // 本 helper 仅由确切版本读取调用；退休不免除原领域正文校验。
        let Some(record) = state
            .catalog
            .assets
            .get(&asset)
            .or_else(|| state.catalog.retired_assets.get(&asset))
        else {
            return Ok(());
        };
        let Some(adapter) = self
            .domain_adapters
            .iter()
            .find(|adapter| adapter.supports(&record.kind))
        else {
            return Ok(());
        };
        adapter.validate_document(bytes)?;
        Ok(())
    }
}
