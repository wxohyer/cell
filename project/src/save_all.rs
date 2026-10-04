//! Production Save All: one reviewed candidate and one publication for every dirty author copy.
use super::*;
use db::{ChangeSetId, ReversibleOperation};

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) fn prepare_save_all(
        &self,
        request: &ProjectCommandRequest,
        ids: &mut G,
    ) -> Result<ProjectChangeSet, ProjectCommandError> {
        let dirty = self
            .state
            .working_copies
            .iter()
            .filter_map(|(asset, copy)| copy.dirty.then_some(*asset))
            .collect::<Vec<_>>();
        // Check the whole write set before decoding any document, including closed views.
        for asset in &dirty {
            for capability in ["project.domain.edit", "project.domain.commit"] {
                self.authorize_requirement(
                    &request.principal,
                    &crate::AuthorizationRequirement::asset(
                        &self.state.catalog,
                        capability,
                        *asset,
                    ),
                )?;
            }
        }
        let mut candidate = self.state.clone();
        let mut forward = Vec::new();
        let mut reverse_chunks = Vec::new();
        for asset in &dirty {
            let adapter = self.adapter_for(*asset)?;
            let mut change = prepare_commit_working_copy(
                &candidate,
                *asset,
                &request.label,
                adapter.as_ref(),
                request.principal.principal(),
                ids,
            )?;
            forward.extend_from_slice(change.forward_changes());
            reverse_chunks.push(change.reverse_changes().to_vec());
            change.apply(&mut candidate).map_err(operation_error)?;
        }
        // Resolve references only after all saved versions exist. Describe dependency changes
        // explicitly as well: dirty copies can introduce references absent from the saved index.
        let mut reads = std::collections::BTreeSet::new();
        for asset in &dirty {
            let adapter = self.adapter_for(*asset)?;
            let references = crate::transaction::validate_domain_reference_details(
                &candidate,
                &request.principal,
                adapter.as_ref(),
                &candidate.working_copies[asset].bytes,
            )?;
            let references = references
                .into_iter()
                .map(|reference| (reference.asset, reference.pinned_revision))
                .collect::<std::collections::BTreeSet<_>>();
            let before = candidate
                .catalog
                .dependencies
                .iter()
                .filter(|edge| edge.source == *asset)
                .cloned()
                .collect::<Vec<_>>();
            let role = format!("domain:{}", adapter.domain());
            candidate
                .catalog
                .dependencies
                .retain(|edge| !(edge.source == *asset && edge.role == role));
            candidate
                .catalog
                .dependencies
                .extend(
                    references
                        .iter()
                        .map(|(target, revision)| db::DependencyEdge {
                            source: *asset,
                            target: *target,
                            pinned_revision: *revision,
                            role: role.clone(),
                        }),
                );
            reads.extend(references.into_iter().map(|(asset, _)| asset));
            let after = candidate
                .catalog
                .dependencies
                .iter()
                .filter(|edge| edge.source == *asset)
                .cloned()
                .collect::<Vec<_>>();
            if before != after {
                forward.push(ProjectChange::AssetDependenciesChanged {
                    asset: *asset,
                    before: before.clone(),
                    after: after.clone(),
                });
                reverse_chunks.push(vec![ProjectChange::AssetDependenciesChanged {
                    asset: *asset,
                    before: after,
                    after: before,
                }]);
            }
        }
        // The normal prepare/apply pipeline rechecks this complete candidate, permissions,
        // domain relations and publication evidence. There are no intermediate publications.
        Ok(ProjectChangeSet::from_states(
            ids.generate::<ChangeSetId>(),
            &request.label,
            None,
            &self.state,
            &candidate,
            forward,
            reverse_chunks.into_iter().rev().flatten().collect(),
            "project.domain.commit",
            crate::ProjectDependencyImpact {
                affected_assets: dirty,
                blocking_dependents: Vec::new(),
            },
        )
        .with_source_reads(&self.state.catalog, reads))
    }
}
