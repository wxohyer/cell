//! Single-content replacement shares the existing version commit builder.
use super::*;
use db::ReversibleOperation;
struct ImportedContent;
impl ProjectDomainAdapter for ImportedContent {
    fn domain(&self) -> cell_semantics::SemanticName {
        "cell.import".parse().unwrap()
    }
    fn supports(&self, _: &db::AssetKind) -> bool {
        true
    }
    fn create_document(&self, _: db::AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(Vec::new())
    }
    fn apply_action(
        &self,
        _: db::AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "raw content has no semantic reducer",
        ))
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if bytes.len() > 64 * 1024 * 1024 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "content replacement exceeds budget",
            ));
        }
        Ok(())
    }
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) async fn prepare_content_replacement(
        &self,
        request: &ProjectCommandRequest,
        ids: &mut G,
    ) -> Result<ProjectChangeSet, ProjectCommandError> {
        let ProjectCommand::ReplaceAssetContent { asset, role, bytes } = &request.command else {
            unreachable!()
        };
        if role != "content" {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "multi-blob replacement requires a complete candidate graph",
            ));
        }
        let record = self.state.catalog.assets.get(asset).ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::TargetNotFound,
                "replacement asset is missing",
            )
        })?;
        let adapter: Arc<dyn ProjectDomainAdapter> = if let Some(adapter) = self
            .domain_adapters
            .iter()
            .find(|a| a.supports(&record.kind))
        {
            adapter.clone()
        } else if !crate::transaction::import_requires_adapter(record.path.as_str()) {
            Arc::new(ImportedContent)
        } else {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "canonical content replacement requires its domain adapter",
            ));
        };
        for capability in ["project.domain.edit", "project.domain.commit"] {
            self.authorize_requirement(
                &request.principal,
                &crate::AuthorizationRequirement::asset(&self.state.catalog, capability, *asset),
            )?;
        }
        crate::transaction::validate_svg_source(record.path.as_str(), bytes)?;
        let preserve_blobs = adapter.supports_preserved_blob_commit(&record.kind)
            && self
                .state
                .catalog
                .current_revision(*asset)
                .is_some_and(|rev| rev.blobs.iter().any(|blob| blob.role != "content"));
        if !preserve_blobs {
            adapter.validate_content_only_commit(&record.kind, bytes)?;
        }
        let mut candidate = self.state.clone();
        let revision = candidate
            .working_copies
            .get(asset)
            .map_or(0, |copy| copy.revision)
            .checked_add(1)
            .ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionOverflow,
                    "replacement author revision overflow",
                )
            })?;
        candidate.working_copies.insert(
            *asset,
            crate::ProjectWorkingCopy {
                domain: adapter.domain().to_string(),
                revision,
                bytes: bytes.clone().into(),
                dirty: true,
            },
        );
        let mut committed = prepare_commit_working_copy(
            &candidate,
            *asset,
            &request.label,
            adapter.as_ref(),
            request.principal.principal(),
            ids,
        )?;
        committed.apply(&mut candidate).map_err(operation_error)?;
        let before_dirty = self
            .state
            .working_copies
            .get(asset)
            .is_some_and(|copy| copy.dirty);
        let mut reverse = committed.reverse_changes().to_vec();
        for change in &mut reverse {
            if let ProjectChange::WorkingCopyChanged { dirty, .. } = change {
                *dirty = before_dirty;
            }
        }
        Ok(ProjectChangeSet::from_states(
            committed.id,
            &request.label,
            request.merge_key.clone(),
            &self.state,
            &candidate,
            committed.forward_changes().to_vec(),
            reverse,
            "project.domain.commit",
            committed.dependency_impact.clone(),
        ))
    }
}
