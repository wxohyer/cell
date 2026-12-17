//! Exact read-only resource exchange evidence from a mounted document project.
use super::*;

impl<S: AsyncStorage> Session<S> {
    fn document_package_head(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
        cursor: Option<crate::ProjectEditCursor>,
    ) -> PortResult<(crate::ResourcePackageSourceHead, BlobId)> {
        self.authorize_project_view()?;
        if self.project() != project {
            return Err(conflict("package belongs to another project"));
        }
        let state = self.state.try_lock().map_err(|error| match error {
            std::sync::TryLockError::WouldBlock => busy(),
            std::sync::TryLockError::Poisoned(_) => ProjectSessionPortError::new(
                ProjectSessionErrorCode::FaultedSession,
                "document resource package source",
                "author state lock poisoned",
            ),
        })?;
        if state.publication_uncertain && !self.publishing.load(Ordering::Acquire) {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RecoveryRequired,
                "document resource package source",
                "recover before exporting a resource package",
            ));
        }
        if state.pending.is_some() || self.publishing.load(Ordering::Acquire) {
            return Err(busy());
        }
        let current = crate::ProjectEditCursor { session: self.session, seq: state.author.sequence };
        if revision.value() != current.seq || cursor.is_some_and(|captured| captured != current) {
            return Err(conflict("original package baseline changed"));
        }
        let image = state.durable_image;
        Ok((
            crate::ResourcePackageSourceHead::document(
                project,
                revision,
                cursor,
                self.session,
                state.author.clone(),
                image,
            ),
            image,
        ))
    }

    pub(super) async fn capture_document_package_source(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
        cursor: Option<crate::ProjectEditCursor>,
        context: OperationContext,
    ) -> PortResult<crate::ResourcePackageSourceHead> {
        context.check(0).map_err(|error| {
            port("document resource package source", storage_read_error(error))
        })?;
        let _generation = self.read_generation()?;
        let (original, image) = self.document_package_head(project, revision, cursor)?;
        // Unlike an editor preview, portable export requires the mounted HEAD
        // to still match its original disk image, even with a read-only mount.
        self.verify_image(image, &context).await?;
        let (current, _) = self.document_package_head(project, revision, cursor)?;
        if !current.same_source(&original) {
            return Err(conflict("document package source changed while capturing its Head"));
        }
        Ok(original)
    }

    pub(super) fn verify_document_package_source(
        &self,
        source: &crate::ResourcePackageSourceEvidence,
    ) -> PortResult<()> {
        let (current, _) = self.document_package_head(
            source.project(),
            source.project_revision(),
            source.author_cursor(),
        )?;
        if !source.document_head_matches(&current) {
            return Err(conflict("original package session or exact document roots changed"));
        }
        for asset in source.assets() {
            self.authorize_asset_view(*asset)?;
        }
        Ok(())
    }
}
