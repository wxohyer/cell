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
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        let head = publisher
            .head()
            .await
            .map_err(|error| persistence_error(error.into()))?;
        if head
            .as_ref()
            .is_none_or(|head| head.generation != self.revision.value())
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "Head changed before domain relation validation",
            ));
        }
        let evidence = crate::domain_relations::validate_candidate(
            &self.storage,
            candidate,
            principal,
            &self.domain_adapters,
            new_objects,
            context,
        )
        .await?;
        if head
            .as_ref()
            .is_none_or(|head| head.schema_version < evidence.minimum_epoch)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "candidate author images require an explicit project format migration",
            ));
        }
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
        if publisher
            .head()
            .await
            .map_err(|error| persistence_error(error.into()))?
            != head
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "Head changed during domain relation validation",
            ));
        }
        Ok(evidence)
    }

    pub(crate) async fn validate_resource_document_epoch(
        &self,
        asset: db::AssetId,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        let Some(record) = self.state.catalog.assets.get(&asset) else {
            return Ok(());
        };
        let Some(adapter) = self
            .domain_adapters
            .iter()
            .find(|adapter| adapter.supports(&record.kind))
        else {
            return Ok(());
        };
        let minimum = adapter.minimum_document_epoch(bytes)?;
        if minimum > 2 {
            let head = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
                &self.storage,
            ))
            .head()
            .await
            .map_err(|error| persistence_error(error.into()))?;
            if head.is_none_or(|head| head.schema_version < minimum) {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "resource author image requires an explicit project format migration",
                ));
            }
        }
        Ok(())
    }
}
