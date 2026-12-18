//! Strong references in document storage. Domain payloads are opaque leaves.
//! A shared immutable directory/root needs decoding only on the first visit.
use super::*;

const REFERENCE_LIMIT: usize = 131072;

type Segments = BTreeSet<BlobId>;
type CacheKey = (BlobId, u64, u32, BlobId, AssetId, u64);

#[derive(Default)]
pub(super) struct RootCache {
    documents: BTreeMap<CacheKey, Arc<Segments>>,
    directory:
        BTreeMap<(BlobId, u64, u32, BlobId, bool), (u8, Option<(AssetId, AssetId)>, Arc<Segments>)>,
    refs: usize,
    verify_payloads: bool,
}

impl RootCache {
    pub(super) fn verifying() -> Self {
        Self {
            verify_payloads: true,
            ..Self::default()
        }
    }
    fn reserve(&mut self, count: usize) -> Result<()> {
        if count > REFERENCE_LIMIT {
            return Err(super::budget("retention reference budget exceeded"));
        }
        if self.refs.saturating_add(count) > REFERENCE_LIMIT
            || self.documents.len() + self.directory.len() >= 8192
        {
            self.documents.clear();
            self.directory.clear();
            self.refs = 0;
        }
        self.refs += count;
        Ok(())
    }

    async fn document<S: AsyncStorage>(
        &mut self,
        reader: &Reader<'_, S>,
        entry: DocumentDirectoryEntry,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<Arc<Segments>> {
        let r = entry.root;
        let key = (
            r.segment,
            r.offset,
            r.length,
            r.digest,
            entry.asset,
            entry.author_revision,
        );
        if let Some(known) = self.documents.get(&key) {
            return Ok(Arc::clone(known));
        }
        let root = reader.read_document_root(entry, budget).await?;
        let bytes = reader
            .read_record(root.first_page, PAGE_LIMIT, budget)
            .await?;
        let groups = pages::decode_index(reader.project_id(), entry.asset, &bytes)?;
        let mut segments = Segments::from([r.segment, root.first_page.segment]);
        for group in groups {
            if self.verify_payloads {
                for window in group.chunks.chunks(16) {
                    reader.read_records(window, PAGE_LIMIT, budget).await?;
                }
            }
            group.retain_segments(&mut segments);
        }
        let segments = Arc::new(segments);
        self.reserve(segments.len())?;
        self.documents.insert(key, Arc::clone(&segments));
        Ok(segments)
    }

    async fn directory<S: AsyncStorage>(
        &mut self,
        reader: &Reader<'_, S>,
        r: Record,
        saved: bool,
        binding: Option<(u8, AssetId, AssetId)>,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<Arc<Segments>> {
        let key = (r.segment, r.offset, r.length, r.digest, saved);
        if let Some((height, bounds, known)) = self.directory.get(&key) {
            if binding.is_some_and(|(h, a, b)| h != *height || *bounds != Some((a, b))) {
                return Err(damaged("retained directory binding changed"));
            }
            return Ok(Arc::clone(known));
        }
        let page = reader.read_directory_page(r, binding, budget).await?;
        let (height, bounds) = (page.height(), page.bounds());
        let mut segments = Segments::from([r.segment]);
        match page {
            DocumentDirectoryPage::Branch { height, children } => {
                for child in children {
                    let branch = Box::pin(self.directory(
                        reader,
                        child.page,
                        saved,
                        Some((height - 1, child.first, child.last)),
                        budget,
                    ))
                    .await?;
                    segments.extend(branch.iter().copied());
                }
            }
            DocumentDirectoryPage::Leaf(entries) => {
                for entry in entries {
                    if saved && entry.saved_revision.is_none() {
                        return Err(damaged("Saved retention entry has no revision"));
                    }
                    if self.verify_payloads {
                        let metadata = reader
                            .read_record(entry.metadata, PAGE_LIMIT, budget)
                            .await?;
                        pages::decode_asset(reader.project_id(), entry.asset, &metadata)?;
                    }
                    segments.insert(entry.metadata.segment);
                    segments.extend(self.document(reader, entry, budget).await?.iter().copied());
                }
            }
        }
        let segments = Arc::new(segments);
        self.reserve(segments.len())?;
        self.directory
            .insert(key, (height, bounds, Arc::clone(&segments)));
        Ok(segments)
    }

    pub(super) async fn retain_archives<S: AsyncStorage>(
        &mut self,
        reader: &Reader<'_, S>,
        roots: Vec<Record>,
        budget: &mut DocumentStorageReadBudget,
        segments: &mut Segments,
    ) -> Result<()> {
        for root in roots {
            segments.extend(
                self.directory(reader, root, false, None, budget)
                    .await?
                    .iter()
                    .copied(),
            );
        }
        Ok(())
    }
    pub(super) async fn saved_segment_count<S: AsyncStorage>(
        &mut self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<usize> {
        Ok(self
            .directory(reader, head.saved_directory, true, None, budget)
            .await?
            .len())
    }

    pub(super) async fn collect<S: AsyncStorage>(
        &mut self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<Segments> {
        let (checkpoint, mut segments) =
            crate::document_storage::recovery::retained_tail(reader, head, budget).await?;
        let selected = Checkpoint::selected(head);
        for state in std::iter::once(selected).chain((checkpoint != selected).then_some(checkpoint))
        {
            segments.insert(state.metadata.segment);
            segments.insert(state.saved_metadata.segment);
            for metadata in [state.metadata, state.saved_metadata] {
                let bytes = reader.read_record(metadata, PAGE_LIMIT, budget).await?;
                let metadata = ProjectMetadata::decode(reader.project_id(), &bytes)?;
                self.retain_archives(
                    reader,
                    metadata.trash.into_iter().map(|b| b.directory).collect(),
                    budget,
                    &mut segments,
                )
                .await?;
            }
            for (directory, saved) in [(state.author, false), (state.saved, true)] {
                let reachable = self
                    .directory(reader, directory, saved, None, budget)
                    .await?;
                segments.extend(reachable.iter().copied());
            }
            segments.extend(
                crate::document_storage::results::collect_retained_segments(
                    reader,
                    state.result_root,
                    budget,
                    self.verify_payloads,
                )
                .await?,
            );
        }
        Ok(segments)
    }
}

impl PageBody {
    pub(super) fn retain_segments(&self, retained: &mut Segments) {
        retained.insert(self.index.segment);
        for location in &self.locations {
            location.retain_segments(retained);
        }
    }
}

/// Only clone immutable handles under the author lock. Walking group/chunk
/// locations can involve many more entries and belongs on the worker.
pub(super) fn history_snapshot(state: &State) -> Result<Vec<Arc<PageBody>>> {
    let mut seen = BTreeMap::new();
    for doc in state.opened.values() {
        for step in &doc.history.steps {
            for body in [&step.before, &step.after] {
                seen.entry((body.index.segment, body.index.offset))
                    .or_insert_with(|| Arc::clone(body));
                if seen.len() > REFERENCE_LIMIT {
                    return Err(super::budget(
                        "retained document history exceeds mark budget",
                    ));
                }
            }
        }
    }
    Ok(seen.into_values().collect())
}
