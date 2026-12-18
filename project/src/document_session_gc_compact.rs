//! Relocate a clean, closed selection into a bounded dense immutable segments.
//! The copy and verification happen before reserving the publication lane.
use super::*;

pub(super) enum CompactAttempt {
    Deferred,
    BudgetLimited,
    Installed(u64),
}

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
    ) -> Result<CompactAttempt> {
        let command = SystemIdGenerator.generate();
        let prepared = match pollster::block_on(pack(reader, head, image, command)) {
            Err(error) if error.code == ProjectErrorCode::BudgetExceeded => {
                return Ok(CompactAttempt::BudgetLimited);
            }
            result => result?,
        };
        if self
            .publishing
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Ok(CompactAttempt::Deferred);
        }
        let _lane = Publishing(&self.publishing);
        let publication = {
            let mut state = self.unchanged(image)?;
            if !state.opened.is_empty() || state.saved_preview.is_some() {
                return Ok(CompactAttempt::Deferred);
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
        Ok(CompactAttempt::Installed(
            publication
                .plan
                .inventory_entries()
                .map(|(_, bytes)| bytes)
                .sum(),
        ))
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

/// Keep metadata and the atomic checkpoint in the primary segment. Spill body
/// pages into additional per-publication segments instead of making the 8 MiB
/// physical segment limit the whole-project compaction limit.
struct DenseBodySegments {
    project: ProjectId,
    command: ProjectCommandId,
    extra: Vec<DocumentSegment>,
}

impl DenseBodySegments {
    fn append(&mut self, primary: &mut DocumentSegment, bytes: &[u8]) -> Result<Record> {
        const PRIMARY_HEADROOM: usize = 1 << 20;
        if self.extra.is_empty()
            && primary.available().saturating_sub(bytes.len()) >= PRIMARY_HEADROOM
        {
            return primary.append_page(bytes);
        }
        if self
            .extra
            .last()
            .is_none_or(|segment| segment.available() < bytes.len())
        {
            let ordinal = u32::try_from(self.extra.len() + 1)
                .map_err(|_| super::super::budget("dense segment count exceeded"))?;
            self.extra
                .push(DocumentSegment::new(self.project, self.command, ordinal));
        }
        self.extra
            .last_mut()
            .expect("body segment exists")
            .append_page(bytes)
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
    let mut bodies = DenseBodySegments {
        project,
        command,
        extra: Vec::new(),
    };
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
                        *slot.insert(bodies.append(&mut segment, &bytes)?)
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
    Ok(
        DocumentPublication::prepare_physical_checkpoint(head, image, next, segment)?
            .with_additional_segments(bodies.extra),
    )
}

#[cfg(test)]
thread_local! {
    pub(in crate::document_session) static LOSE_RELOCATION_ACK: std::cell::Cell<bool> = const {std::cell::Cell::new(false)};
}

#[cfg(test)]
mod dense_tests {
    use super::*;

    #[test]
    fn incompressible_bodies_spill_without_consuming_primary_checkpoint_headroom() {
        let project = SystemIdGenerator.generate();
        let command = SystemIdGenerator.generate();
        let mut primary = DocumentSegment::new(project, command, 0);
        let mut bodies = DenseBodySegments {
            project,
            command,
            extra: Vec::new(),
        };
        let mut seed = 47u64;
        let mut locations = BTreeSet::new();
        for _ in 0..(24 << 4) {
            let bytes = (0..PAGE_LIMIT)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    seed as u8
                })
                .collect::<Vec<_>>();
            locations.insert(bodies.append(&mut primary, &bytes).unwrap().segment);
        }
        assert!(locations.contains(&primary.inventory_entry().0));
        assert!(bodies.extra.len() >= 2);
        assert!(primary.available() >= 1 << 20);
        assert!(
            bodies
                .extra
                .iter()
                .all(|s| s.inventory_entry().1 <= 8 << 20)
        );
    }
}
