//! Candidate validation shared by preparation, publication, and history moves.
use super::*;
use cell_storage::OperationContext;
use db::{BlobId, ReversibleOperation};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub(super) struct RelationCertificate {
    principal: cell_permission::PrincipalId,
    policy_digest: BlobId,
    adapter_count: usize,
    objects: BTreeMap<BlobId, u64>,
}

impl RelationCertificate {
    fn new(
        state: &ProjectResourceState,
        principal: &PrincipalContext,
        adapter_count: usize,
        objects: BTreeMap<BlobId, u64>,
    ) -> Self {
        let policy_digest = BlobId::for_bytes(
            &serde_json::to_vec(&state.catalog.policies)
                .expect("project policy set must remain serializable"),
        );
        Self {
            principal: principal.principal(),
            policy_digest,
            adapter_count,
            objects,
        }
    }

    fn matches(
        &self,
        state: &ProjectResourceState,
        principal: &PrincipalContext,
        adapter_count: usize,
    ) -> bool {
        self.principal == principal.principal()
            && self.policy_digest
                == BlobId::for_bytes(
                    &serde_json::to_vec(&state.catalog.policies)
                        .expect("project policy set must remain serializable"),
                )
            && self.adapter_count == adapter_count
    }
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) fn relation_roots_for_change(
        &self,
        change: &ProjectChangeSet,
        candidate: &ProjectResourceState,
    ) -> BTreeSet<db::AssetId> {
        let mut changed = BTreeSet::new();
        let mut roots = BTreeSet::new();
        for operation in change.operations() {
            match operation {
                crate::ProjectResourceOperation::SetWorkingCopy { asset, .. }
                | crate::ProjectResourceOperation::SetAsset { id: asset, .. }
                | crate::ProjectResourceOperation::SetRetiredAsset { id: asset, .. } => {
                    changed.insert(*asset);
                    roots.insert(*asset);
                }
                crate::ProjectResourceOperation::SetRevisionRecord { .. } => {}
                crate::ProjectResourceOperation::SetDependencies { before, after } => {
                    for edge in before.iter().chain(after) {
                        changed.insert(edge.source);
                        roots.insert(edge.source);
                    }
                }
                _ => {}
            }
        }
        for edge in &candidate.catalog.dependencies {
            if changed.contains(&edge.target) {
                roots.insert(edge.source);
            }
        }
        roots
    }

    pub(super) fn relation_certificate_matches(&self, principal: &PrincipalContext) -> bool {
        self.relation_certificate
            .as_ref()
            .is_some_and(|certificate| {
                certificate.matches(&self.state, principal, self.domain_adapters.len())
            })
    }

    pub(super) fn refresh_relation_certificate(
        &mut self,
        principal: &PrincipalContext,
        evidence: &crate::domain_relations::ProjectRelationEvidence,
    ) {
        if self
            .domain_adapters
            .iter()
            .any(|adapter| adapter.validates_relations())
        {
            let mut objects = self
                .relation_certificate
                .as_ref()
                .map(|certificate| certificate.objects.clone())
                .unwrap_or_default();
            objects.extend(evidence.objects.iter().map(|(hash, len)| (*hash, *len)));
            self.relation_certificate = Some(RelationCertificate::new(
                &self.state,
                principal,
                self.domain_adapters.len(),
                objects,
            ));
        } else {
            self.relation_certificate = None;
        }
    }

    pub(super) async fn complete_domain_relations(
        &self,
        principal: &PrincipalContext,
        mut change: ProjectChangeSet,
        context: &OperationContext,
    ) -> Result<ProjectChangeSet, ProjectCommandError> {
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
        let roots = self
            .relation_certificate_matches(principal)
            .then(|| self.relation_roots_for_change(&change, &candidate));
        let evidence = self
            .validate_candidate_relations(
                principal,
                &candidate,
                &change.new_objects(),
                context,
                roots.as_ref(),
            )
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
        roots: Option<&BTreeSet<db::AssetId>>,
    ) -> Result<crate::domain_relations::ProjectRelationEvidence, ProjectCommandError> {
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
        let evidence = match roots {
            Some(roots) => {
                crate::domain_relations::validate_candidate_roots(
                    &self.storage,
                    candidate,
                    principal,
                    &self.domain_adapters,
                    new_objects,
                    context,
                    roots,
                )
                .await?
            }
            None => {
                crate::domain_relations::validate_candidate(
                    &self.storage,
                    candidate,
                    principal,
                    &self.domain_adapters,
                    new_objects,
                    context,
                )
                .await?
            }
        };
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
        let mut required_objects = evidence.objects.clone();
        if roots.is_some() {
            if let Some(certificate) = &self.relation_certificate {
                required_objects
                    .extend(certificate.objects.iter().map(|(hash, len)| (*hash, *len)));
            }
        }
        let existing: BTreeMap<_, _> = self
            .state
            .catalog
            .revisions
            .values()
            .flat_map(|revision| &revision.blobs)
            .filter_map(|blob| {
                required_objects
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
