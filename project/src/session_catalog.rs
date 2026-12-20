//! AcceptedRoot uses existing command preparation, not a second Catalog reducer.
use super::*;
use std::collections::BTreeMap;



impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// Shared by durable and accepted checkpoints. Checkpoints only name saved
    /// revisions and do not commit documents or enter transient operation history.
    pub(super) async fn prepare_checkpoint_change(
        &self,
        request: &ProjectCommandRequest,
        message: &str,
        ids: &mut G,
    ) -> Result<ProjectChangeSet, ProjectCommandError> {
        self.authorize(&request.principal, "project.checkpoint")?;
        let saved = self
            .state
            .catalog
            .assets
            .iter()
            .filter_map(|(asset, record)| {
                record.current_revision.map(|revision| (*asset, revision))
            })
            .collect::<BTreeMap<_, _>>();
        for asset in saved.keys() {
            self.authorize_requirement(
                &request.principal,
                &crate::AuthorizationRequirement::asset(&self.state.catalog, "asset.view", *asset),
            )?;
        }
        let evidence = self
            .validate_candidate_relations(
                &request.principal,
                &self.state,
                &Default::default(),
                &cell_storage::OperationContext::default(),
            )
            .await?;
        let checkpoint = ids.generate::<db::ProjectCheckpointId>();
        let mut candidate = self.state.clone();
        candidate.catalog.checkpoints.insert(
            checkpoint,
            db::ProjectCheckpoint {
                id: checkpoint,
                created_at: chrono::Utc::now(),
                author: request.principal.principal(),
                message: message.into(),
                revisions: saved,
            },
        );
        candidate.catalog.updated_at = chrono::Utc::now();
        let mut change = ProjectChangeSet::from_states(
            db::ChangeSetId::from_raw(request.command_id.into_raw()),
            &request.label,
            None,
            &self.state,
            &candidate,
            vec![ProjectChange::CheckpointCreated { checkpoint }],
            Vec::new(),
            "project.checkpoint",
            crate::ProjectDependencyImpact::default(),
        );
        change.relation_evidence = evidence;
        self.authorize_change_set(&request.principal, &change, false)?;
        Ok(change)
    }

}


