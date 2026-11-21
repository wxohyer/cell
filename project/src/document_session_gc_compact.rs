//! Relocate a clean, closed selection into a bounded dense immutable segment.
//! The copy and verification happen before reserving the publication lane.
use super::*;

impl Runner {
    pub(super) fn has_relocation(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| state.pending.as_ref().is_some_and(|p| p.relocating))
    }

    pub(super) fn reconcile_relocation(&self) -> Result<()> {
        if !self.has_relocation() {
            return Ok(());
        }
        self.publishing
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| {
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "document publication in progress",
                )
            })?;
        let _lane = Publishing(&self.publishing);
        let pending = self
            .state
            .lock()
            .map_err(|_| damaged("document state lock poisoned"))?
            .pending
            .as_ref()
            .filter(|p| p.relocating)
            .cloned();
        if let Some(pending) = pending {
            self.install_relocation(&pending)?;
        }
        Ok(())
    }

    pub(super) fn compact_clean(
        &self,
        reader: &Reader<'_, DesktopFsStorage>,
        head: &DocumentStorageHead,
        image: BlobId,
    ) -> Result<Option<u64>> {
        let command = SystemIdGenerator.generate();
        let prepared = match pollster::block_on(pack(reader, head, image, command)) {
            Err(error) if error.code == ProjectErrorCode::BudgetExceeded => return Ok(None),
            result => result?,
        };
        if self
            .publishing
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Ok(None);
        }
        let _lane = Publishing(&self.publishing);
        let publication = {
            let mut state = self.unchanged(image)?;
            if !state.opened.is_empty() || state.saved_preview.is_some() {
                return Ok(None);
            }
            let publication = Arc::new(Publication {
                relocating: true,
                plan: prepared,
                created: None,
                saving: false,
                command,
                ticket: None,
                result_index: Arc::clone(&state.result_index),
            });
            state.pending = Some(Arc::clone(&publication));
            state.publication_uncertain = true;
            publication
        };
        self.install_relocation(&publication)?;
        Ok(Some(publication.plan.inventory_entry().1))
    }

    fn install_relocation(&self, publication: &Publication) -> Result<()> {
        // A missing acknowledgement leaves this exact frozen plan in the
        // standard session recovery lane. Reentry confirms either selected HEAD.
        let image = pollster::block_on(publication.plan.install(
            &self.publisher,
            &self.writer,
            &OperationContext::default(),
        ))?;
        #[cfg(test)]
        if LOSE_RELOCATION_ACK.with(|armed| armed.replace(false)) {
            return Err(damaged("injected loss of dense checkpoint acknowledgement"));
        }
        let mut state = self
            .state
            .lock()
            .map_err(|_| damaged("document state lock poisoned"))?;
        state.durable = publication.plan.target().clone();
        state.author = state.durable.clone();
        state.durable_image = image;
        state.saved_preview = None;
        state.pending = None;
        state.publication_uncertain = false;
        // A cold inventory also discovers a partially staged earlier relocation.
        *self
            .inventory
            .lock()
            .map_err(|_| damaged("document inventory poisoned"))? = None;
        Ok(())
    }
}

async fn pack(
    reader: &Reader<'_, DesktopFsStorage>,
    head: &DocumentStorageHead,
    image: BlobId,
    command: ProjectCommandId,
) -> Result<DocumentPublication> {
    let mut budget = DocumentStorageReadBudget::new(GC_READ_BYTES, GC_READ_RANGES);
    let project = head.project;
    let mut segment = DocumentSegment::new(project, command, 0);
    let mut entries = reader
        .directory_entries(
            DocumentDirectorySource::Saved(head.saved_directory),
            None,
            MAX_INITIAL_ASSETS + 1,
            &mut budget,
        )
        .await?;
    if entries.len() > MAX_INITIAL_ASSETS {
        return Err(super::super::budget(
            "closed selection exceeds relocation document budget",
        ));
    }
    // Multiple references to the same content occupy one immutable leaf.
    let mut copied = BTreeMap::new();
    for entry in &mut entries {
        let mut root = reader.read_document_root(*entry, &mut budget).await?;
        let index = reader
            .read_record(root.first_page, PAGE_LIMIT, &mut budget)
            .await?;
        let mut locations = pages::decode_index(project, entry.asset, &index)?;
        for group in &mut locations {
            for chunk in &mut group.chunks {
                // Authenticate the original location even if its digest was
                // already seen at a different address.
                let bytes = reader.read_record(*chunk, PAGE_LIMIT, &mut budget).await?;
                *chunk = match copied.entry((chunk.digest, chunk.length)) {
                    std::collections::btree_map::Entry::Occupied(slot) => *slot.get(),
                    std::collections::btree_map::Entry::Vacant(slot) => {
                        *slot.insert(segment.append_page(&bytes)?)
                    }
                };
            }
        }
        root.first_page = pages::append_index(project, entry.asset, &locations, &mut segment)?;
        entry.root = segment.append_page(&root.encode(project)?)?;
        let bytes = reader
            .read_record(entry.metadata, PAGE_LIMIT, &mut budget)
            .await?;
        pages::decode_asset(project, entry.asset, &bytes)?;
        entry.metadata = segment.append_page(&bytes)?;
    }
    let directory = pages::append_directory(project, entries, &mut segment)?;
    let metadata = segment.append_page(
        &reader
            .read_record(head.project_metadata, PAGE_LIMIT, &mut budget)
            .await?,
    )?;
    let result_root = match head.result_root {
        Some(root) => {
            Some(segment.append_page(&reader.read_record(root, PAGE_LIMIT, &mut budget).await?)?)
        }
        None => None,
    };
    let next = Checkpoint {
        author: directory,
        saved: directory,
        metadata,
        saved_metadata: metadata,
        result_root,
        ..Checkpoint::selected(head)
    };
    DocumentPublication::prepare_physical_checkpoint(head, image, next, segment)
}

#[cfg(test)]
thread_local! {
    pub(in crate::document_session) static LOSE_RELOCATION_ACK: std::cell::Cell<bool> = const {std::cell::Cell::new(false)};
}
