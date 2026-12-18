use super::{pages::DIRECTORY_MAX_ITEMS, *};

pub(crate) const DIRECTORY_MAX_ASSETS: usize = 65536;
type Binding = (u8, AssetId, AssetId);

#[derive(Default)]
pub(crate) struct DirectoryChanges {
    pub changed: Vec<(DocumentDirectoryEntry, Option<DocumentDirectoryEntry>)>,
    pub removed: Vec<AssetId>,
}

impl<S: AsyncStorage + ?Sized> DocumentStorageReader<'_, S> {
    pub(crate) async fn verify_directory_root(
        &self,
        source: DocumentDirectorySource,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<()> {
        let (root, saved) = match source {
            DocumentDirectorySource::Author(root) => (root, false),
            DocumentDirectorySource::Saved(root) => (root, true),
        };
        if let DocumentDirectoryPage::Leaf(entries) =
            self.read_directory_page(root, None, budget).await?
            && saved
            && entries.iter().any(|entry| entry.saved_revision.is_none())
        {
            return Err(damaged("Saved directory entry lacks an exact revision"));
        }
        Ok(())
    }

    pub(crate) async fn read_directory_page(
        &self,
        page: DocumentStorageRecordRef,
        binding: Option<Binding>,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<DocumentDirectoryPage> {
        let bytes = self
            .read_record(page, DOCUMENT_PAGE_MAX_BYTES, budget)
            .await?;
        let page = DocumentDirectoryPage::decode(self.project, &bytes)?;
        if binding.is_some_and(|(height, first, last)| {
            page.height() != height || page.bounds() != Some((first, last))
        }) {
            return Err(damaged("document directory child binding"));
        }
        Ok(page)
    }

    /// Traverse metadata addresses in AssetId order. Unrelated branches before
    /// the cursor and after the requested window require no reads.
    pub(crate) async fn directory_entries(
        &self,
        source: DocumentDirectorySource,
        after: Option<AssetId>,
        count: usize,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<Vec<DocumentDirectoryEntry>> {
        let (root, saved) = match source {
            DocumentDirectorySource::Author(root) => (root, false),
            DocumentDirectorySource::Saved(root) => (root, true),
        };
        self.directory_subtree(root, None, saved, after, count, budget)
            .await
    }

    async fn directory_subtree(
        &self,
        root: DocumentStorageRecordRef,
        binding: Option<Binding>,
        saved: bool,
        after: Option<AssetId>,
        count: usize,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<Vec<DocumentDirectoryEntry>> {
        let mut paths = vec![(root, binding)];
        let mut entries = Vec::new();
        while let Some((addr, binding)) = paths.pop() {
            match self.read_directory_page(addr, binding, budget).await? {
                DocumentDirectoryPage::Leaf(leaf) => {
                    if saved && leaf.iter().any(|entry| entry.saved_revision.is_none()) {
                        return Err(damaged("Saved directory entry lacks an exact revision"));
                    }
                    let start = leaf
                        .partition_point(|entry| after.is_some_and(|after| entry.asset <= after));
                    entries.extend(leaf.into_iter().skip(start).take(count - entries.len()));
                    if entries.len() == count {
                        break;
                    }
                }
                DocumentDirectoryPage::Branch { height, children } => {
                    paths.extend(
                        children
                            .into_iter()
                            .rev()
                            .filter(|child| after.is_none_or(|after| child.last > after))
                            .map(|child| (child.page, Some((height - 1, child.first, child.last)))),
                    );
                }
            }
        }
        Ok(entries)
    }

    /// Copy the insertion path, splitting only the full pages on that path.
    pub(crate) async fn insert_directory_entry(
        &self,
        root: DocumentStorageRecordRef,
        entry: DocumentDirectoryEntry,
        segment: &mut segment::DocumentSegment,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<DocumentStorageRecordRef> {
        let mut parents = Vec::new();
        let mut addr = root;
        let mut binding = None;
        let mut entries = loop {
            match self.read_directory_page(addr, binding, budget).await? {
                DocumentDirectoryPage::Leaf(entries) => break entries,
                DocumentDirectoryPage::Branch { height, children } => {
                    let index = children
                        .partition_point(|child| child.last < entry.asset)
                        .min(children.len() - 1);
                    let child = children[index];
                    addr = child.page;
                    binding = Some((height - 1, child.first, child.last));
                    parents.push((height, children, index));
                }
            }
        };
        let index = entries
            .binary_search_by_key(&entry.asset, |existing| existing.asset)
            .err()
            .ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "document identity was already accepted",
                )
            })?;
        entries.insert(index, entry);
        let mut pages = split_pages(entries, DocumentDirectoryPage::Leaf);
        for (height, mut children, index) in parents.into_iter().rev() {
            let replacement = pages
                .into_iter()
                .map(|p| self.append_directory_child(p, segment))
                .collect::<Result<Vec<_>>>()?;
            children.splice(index..=index, replacement);
            pages = split_pages(children, |children| DocumentDirectoryPage::Branch {
                height,
                children,
            });
        }
        let root = if pages.len() == 1 {
            pages.pop().unwrap()
        } else {
            let height = pages[0].height() + 1;
            let children = pages
                .into_iter()
                .map(|p| self.append_directory_child(p, segment))
                .collect::<Result<_>>()?;
            DocumentDirectoryPage::Branch { height, children }
        };
        segment.append_page(&root.encode(self.project)?)
    }

    fn append_directory_child(
        &self,
        page: DocumentDirectoryPage,
        segment: &mut segment::DocumentSegment,
    ) -> Result<DocumentDirectoryChild> {
        let (first, last) = page
            .bounds()
            .expect("insertion produces non-empty children");
        Ok(DocumentDirectoryChild {
            first,
            last,
            page: segment.append_page(&page.encode(self.project)?)?,
        })
    }

    /// Compare exact author and Saved entries, pruning shared or identically
    /// partitioned subtrees. A split can change page boundaries, so compare
    /// those bounded subtrees by global key instead of comparing leaf slots.
    pub(crate) async fn changed_author_entries(
        &self,
        author: DocumentStorageRecordRef,
        saved: DocumentStorageRecordRef,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<DirectoryChanges> {
        let mut changed = DirectoryChanges::default();
        let mut paths = vec![(author, saved, None)];
        while let Some((author_ref, saved_ref, binding)) = paths.pop() {
            if author_ref == saved_ref {
                continue;
            }
            let author = self
                .read_directory_page(author_ref, binding, budget)
                .await?;
            let saved = self.read_directory_page(saved_ref, binding, budget).await?;
            match (author, saved) {
                (DocumentDirectoryPage::Leaf(author), DocumentDirectoryPage::Leaf(saved)) => {
                    compare_entries(author, saved, &mut changed)?;
                }
                (
                    DocumentDirectoryPage::Branch {
                        height,
                        children: author,
                    },
                    DocumentDirectoryPage::Branch {
                        height: saved_height,
                        children: saved,
                    },
                ) if height == saved_height
                    && author.len() == saved.len()
                    && author
                        .iter()
                        .zip(&saved)
                        .all(|(a, b)| (a.first, a.last) == (b.first, b.last)) =>
                {
                    paths.extend(
                        author
                            .into_iter()
                            .zip(saved)
                            .rev()
                            .map(|(a, b)| (a.page, b.page, Some((height - 1, a.first, a.last)))),
                    );
                }
                _ => {
                    let a = self
                        .directory_subtree(
                            author_ref,
                            binding,
                            false,
                            None,
                            DIRECTORY_MAX_ASSETS + 1,
                            budget,
                        )
                        .await?;
                    let b = self
                        .directory_subtree(
                            saved_ref,
                            binding,
                            true,
                            None,
                            DIRECTORY_MAX_ASSETS + 1,
                            budget,
                        )
                        .await?;
                    if a.len() > DIRECTORY_MAX_ASSETS || b.len() > DIRECTORY_MAX_ASSETS {
                        return Err(directory_budget());
                    }
                    compare_entries(a, b, &mut changed)?;
                }
            }
        }
        Ok(changed)
    }
}

fn split_pages<T>(
    mut rows: Vec<T>,
    build: impl Fn(Vec<T>) -> DocumentDirectoryPage,
) -> Vec<DocumentDirectoryPage> {
    if rows.len() <= DIRECTORY_MAX_ITEMS {
        return vec![build(rows)];
    }
    let right = rows.split_off(rows.len() / 2);
    vec![build(rows), build(right)]
}

fn compare_entries(
    author: Vec<DocumentDirectoryEntry>,
    saved: Vec<DocumentDirectoryEntry>,
    changed: &mut DirectoryChanges,
) -> Result<()> {
    let mut saved = saved.into_iter().peekable();
    for author in author {
        while let Some(old) = saved.next_if(|old| old.asset < author.asset) {
            changed.push_removed(old)?;
        }
        let before = saved.next_if(|old| old.asset == author.asset);
        if let Some(before) = before {
            if before.saved_revision.is_none()
                || before.author_revision > author.author_revision
                || (before.author_revision == author.author_revision
                    && (before.root != author.root || before.saved_revision != author.saved_revision))
            {
                return Err(damaged("invalid changed document identity or revision"));
            }
        }
        if Some(author) != before {
            if author.saved_revision.is_none() {
                return Err(damaged("author document has no exact save identity"));
            }
            if changed.changed.len() == DIRECTORY_MAX_ASSETS {
                return Err(directory_budget());
            }
            changed.changed.push((author, before));
        }
    }
    for old in saved {
        changed.push_removed(old)?;
    }
    Ok(())
}

impl DirectoryChanges {
    fn push_removed(&mut self, saved: DocumentDirectoryEntry) -> Result<()> {
        if saved.saved_revision.is_none() {
            return Err(damaged("removed Saved document has no exact revision"));
        }
        if self.removed.len() >= DIRECTORY_MAX_ASSETS { return Err(directory_budget()); }
        self.removed.push(saved.asset);
        Ok(())
    }
}

fn directory_budget() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::BudgetExceeded,
        "document directory asset limit",
    )
}
