//! An already opened Full for one unchanged Saved entrypoint target.
//! The ticket owns no author root and expires with the exact source StateRoot.
use super::*;
use crate::history::reference_resource_save::same_saved;

pub(crate) struct CleanSavedEntrypointSource {
    owner: AssetId,
    source: ObjectRef,
    publication: ObjectRef,
    head: BlobId,
    author: AuthorOwner,
    selection: SavedOwner,
    image: ObjectRef,
    raw: ObjectRef,
    root: crate::WeakProjectDocumentBytes,
    adapter: Arc<dyn ProjectDomainAdapter>,
    rules: Arc<dyn std::any::Any + Send + Sync>,
    profile: crate::ProjectDomainPersistenceDescriptor,
}

impl CleanSavedEntrypointSource {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn capture(
        current: &ValidatedState,
        physical_selections: &BTreeMap<AssetId, SavedOwner>,
        physical: &ProjectResourceState,
        published: &PublishedCommit,
        publication: &ObjectRef,
        head: &[u8],
        audit: &ready_audit::ReadyAudit,
        b: &mut Budget,
    ) -> Result<Option<Arc<Self>>> {
        if current.owners.len() != 1
            || current.selections.len() != 1
            || physical_selections.len() != 1
            || current.root.catalog != published.catalog
            || current.root.settings != published.settings
            || current.root.folders != published.folders
            || current.root.archive != published.archive
            || !current.archive_value.entries.is_empty()
            || !current.selected_archive_value.entries.is_empty()
        {
            return Ok(None);
        }
        let Some((&owner, author)) = current.owners.first_key_value() else {
            return Ok(None);
        };
        let (Some(selection), Some(physical_selection), Some(copy), Some(opened)) = (
            current.selections.get(&owner),
            physical_selections.get(&owner),
            current.state.working_copies.get(&owner),
            current.resolved_images.get(&author.image),
        ) else {
            return Ok(None);
        };
        let (Some(adapter), Some(root)) = (&opened.opened_by, copy.bytes.working_state()) else {
            return Ok(None);
        };
        if !adapter.supports_same_job_saved_image_reuse()
            || copy.dirty
            || copy.domain != opened.record.codec.domain
            || !copy.bytes.is_materialized()
            || !opened.body.ptr_eq(&copy.bytes)
            || author.image != selection.image
            || author.revision != copy.revision
            || selection.author_revision != copy.revision
            || !same_saved(selection, physical_selection)
            || !author.auxiliary.is_empty()
            || !author.pinned_content.is_empty()
            || !opened.record.auxiliary.is_empty()
            || !opened.record.pinned_content.is_empty()
            || !root.referenced_assets().is_empty()
        {
            return Ok(None);
        }
        let (Some(profile), Some(rules), Some(revision)) = (
            adapter.persistence_descriptor(),
            adapter.cold_ready_rules_epoch(),
            physical.catalog.revisions.get(&selection.revision),
        ) else {
            return Ok(None);
        };
        match audit.permits(adapter, b) {
            Ok(true) => {}
            Ok(false) => return Ok(None),
            Err(error) if error.code == crate::ProjectErrorCode::InvalidRequest => return Ok(None),
            Err(error) => return Err(error),
        }
        let raw = saved_content_reference(current.reference.project, selection, revision, b)?;
        let Representation::Full { body, .. } = &opened.record.representation else {
            return Ok(None);
        };
        if body != &raw
            || opened.canonical_len != Some(raw.length)
            || copy.bytes.size_upper_bound() as u64 != raw.length
            || root.schema() != profile.working_schema
        {
            return Ok(None);
        }
        verify_saved_image(
            current.reference.project,
            selection,
            &raw,
            &opened.record,
            adapter.as_ref(),
            b,
        )?;
        let Some(image) = current.images.get(&author.image.to_string(), b)? else {
            return Ok(None);
        };
        let bytes = (std::mem::size_of::<Self>() + 2 * std::mem::size_of::<usize>() + 128) as u64;
        b.work(bytes + head.len() as u64)?;
        b.stage(bytes)?;
        b.resident(bytes)?;
        Ok(Some(Arc::new(Self {
            owner,
            source: current.reference.clone(),
            publication: publication.clone(),
            head: BlobId::for_bytes(head),
            author: author.clone(),
            selection: selection.clone(),
            image: image.clone(),
            raw,
            root: copy.bytes.downgrade(),
            adapter: adapter.clone(),
            rules,
            profile,
        })))
    }

    pub(crate) fn owner(&self) -> AssetId {
        self.owner
    }

    pub(crate) fn rules_current(&self) -> bool {
        self.adapter.supports_same_job_saved_image_reuse()
            && self.adapter.persistence_descriptor() == Some(self.profile)
            && self
                .adapter
                .cold_ready_rules_epoch()
                .is_some_and(|rules| Arc::ptr_eq(&self.rules, &rules))
    }

    pub(crate) fn matches_adapter(&self, adapter: &Arc<dyn ProjectDomainAdapter>) -> bool {
        Arc::ptr_eq(adapter, &self.adapter) && self.rules_current()
    }

    pub(crate) fn matches_copy(&self, copy: &crate::ProjectWorkingCopy) -> bool {
        !copy.dirty
            && copy.revision == self.author.revision
            && self
                .root
                .upgrade()
                .is_some_and(|root| root.ptr_eq(&copy.bytes))
            && copy.bytes.is_materialized()
            && copy.bytes.size_upper_bound() as u64 == self.raw.length
            && copy.bytes.working_state().is_some_and(|root| {
                root.schema() == self.profile.working_schema && root.referenced_assets().is_empty()
            })
    }

    pub(crate) fn matches_runtime(&self, runtime: &Runtime) -> bool {
        runtime.state_root == self.source
            && runtime.head.head.root_view.published_commit == self.publication
            && runtime.owners.get(&self.owner) == Some(&self.author)
            && runtime
                .selections
                .get(&self.owner)
                .is_some_and(|row| same_saved(row, &self.selection))
            && runtime
                .physical_selections
                .get(&self.owner)
                .is_some_and(|row| same_saved(row, &self.selection))
            && runtime.pending_count == 0
    }

    pub(super) fn qualifies(
        &self,
        source: &ObjectRef,
        copy: &crate::ProjectWorkingCopy,
        tables: &VerifiedResourceSource,
        image_ref: &ObjectRef,
        image: &Image,
    ) -> bool {
        source == &self.source
            && self.matches_copy(copy)
            && self.rules_current()
            && tables.owners.get(&self.owner) == Some(&self.author)
            && tables
                .saved
                .get(&self.owner)
                .is_some_and(|row| same_saved(row, &self.selection))
            && tables.archive.entries.is_empty()
            && tables.selected_archive.entries.is_empty()
            && image_ref == &self.image
            && image.owner == self.owner
            && image.id == self.author.image
            && image.author_revision == self.author.revision
            && image.auxiliary.is_empty()
            && image.pinned_content.is_empty()
            && matches!(&image.representation, Representation::Full { body, semantic_digest }
                if body == &self.raw && *semantic_digest == self.raw.digest)
    }

    pub(super) async fn refresh<S: AsyncStorage>(
        &self,
        storage: &S,
        adapter: &Arc<dyn ProjectDomainAdapter>,
        state: &ProjectResourceState,
        copy: &crate::ProjectWorkingCopy,
        b: &mut Budget,
    ) -> Result<()> {
        require(
            Arc::ptr_eq(adapter, &self.adapter),
            "Saved entrypoint adapter changed",
        )?;
        let project = self.source.project;
        let publication: PublishedCommit = codec::read(
            storage,
            &self.publication,
            project,
            Role::PublishedCommit,
            b,
        )
        .await?;
        require(
            publication.owners.count == 1,
            "Saved entrypoint physical owner count",
        )?;
        let index = Index::load(storage, &publication.owners, project, b).await?;
        let selection_ref = index
            .get(&self.owner.to_string(), b)?
            .ok_or_else(|| invalid("Saved entrypoint physical owner missing"))?;
        let selection: SavedOwner =
            codec::read(storage, selection_ref, project, Role::SavedOwner, b).await?;
        require(
            index.len() == 1 && same_saved(&selection, &self.selection),
            "Saved entrypoint exact physical selection changed",
        )?;
        let owner = state
            .catalog
            .assets
            .get(&self.owner)
            .ok_or_else(|| invalid("Saved entrypoint active owner missing"))?;
        let revision = state
            .catalog
            .revisions
            .get(&selection.revision)
            .ok_or_else(|| invalid("Saved entrypoint revision missing"))?;
        let content = saved_content_reference(project, &selection, revision, b)?;
        require(
            content == self.raw,
            "Saved entrypoint exact revision content changed",
        )?;
        let bytes = codec::read_raw(storage, &content, project, Role::RawBody, b).await?;
        b.work(
            content
                .length
                .checked_mul(2)
                .ok_or_else(|| budget("Saved entrypoint byte comparison"))?,
        )?;
        require(
            self.matches_copy(copy)
                && copy
                    .bytes
                    .materialize(self.profile.max_body_bytes as usize)?
                    == bytes.as_slice(),
            "Saved entrypoint exact immutable baseline differs",
        )?;
        super::super::saved_anchor::verify_auxiliary(
            storage,
            &ObjectBatch::default(),
            project,
            self.owner,
            None,
            &owner.kind,
            &bytes,
            &[],
            adapter.as_ref(),
            b,
        )
        .await
    }

    pub(super) async fn recheck_head<S: AsyncStorage>(
        &self,
        storage: &S,
        b: &mut Budget,
    ) -> Result<()> {
        b.io(CONTROL_BYTES)?;
        b.work(CONTROL_BYTES)?;
        b.stage(CONTROL_BYTES)?;
        b.resident(CONTROL_BYTES)?;
        let head = codec::head_bytes(storage)
            .await?
            .ok_or_else(|| invalid("Saved entrypoint HEAD missing"))?;
        require(
            BlobId::for_bytes(&head) == self.head,
            "Saved entrypoint exact publication HEAD changed",
        )?;
        require(
            self.rules_current(),
            "Saved entrypoint rules changed during archive reads",
        )
    }
}
