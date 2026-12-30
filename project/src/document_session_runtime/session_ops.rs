//! 文档会话基础读取、视图挂载、镜像校验、基线检查与依赖验证方法。

use super::*;

impl<S: AsyncStorage> Session<S> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(in super::super) fn install_native_maintenance(
        &mut self,
        root: &std::path::Path,
        pin: Arc<gc_native::ReaderLease>,
        identity: &cell_storage::DesktopProjectMountIdentity,
    ) -> Result<()> {
        self.maintenance = Some(gc_native::Maintenance::new(
            root,
            pin,
            self.writer.clone(),
            Arc::clone(&self.state),
            Arc::clone(&self.publishing),
            identity,
        )?);
        Ok(())
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(super) fn read_generation(&self) -> PortResult<Option<Arc<gc_native::ReaderLease>>> {
        self.maintenance
            .as_ref()
            .map(gc_native::Maintenance::read_pin)
            .transpose()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    pub(super) fn read_generation(&self) -> PortResult<()> {
        Ok(())
    }

    pub(super) fn project(&self) -> ProjectId {
        self.metadata.manifest.project_id
    }

    pub(super) fn lock(&self) -> PortResult<MutexGuard<'_, State>> {
        self.state.lock().map_err(|_| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::FaultedSession,
                "document session",
                "author state lock poisoned",
            )
        })
    }

    pub(super) fn check(&self, scope: &AuthorizationRequirement) -> PortResult<()> {
        authorize(&self.metadata.policies, &self.principal, scope)
            .map_err(|error| port("authorize document", error))
    }

    pub(super) fn check_asset(&self, asset: AssetId, capability: &str) -> PortResult<()> {
        let scope = requirement(self.project(), Some(asset), capability)
            .map_err(|error| port("authorize document", error))?;
        self.check(&scope)
    }

    pub(super) fn writer(&self) -> PortResult<&ProjectReferenceWriterGuard> {
        let guard = self.writer.as_ref().ok_or_else(|| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::ReadOnly,
                "document command",
                "the session is read only",
            )
        })?;
        guard
            .check(self.project())
            .map_err(|error| port("check document writer", error))?;
        Ok(guard)
    }

    pub(super) fn check_baseline(&self, baseline: ProjectDocumentBaseline, state: &State) -> PortResult<()> {
        let valid = if baseline.saved {
            baseline.project_revision.value() == state.durable.saved_through
                && state.saved_preview.as_ref().is_some_and(|doc| {
                    doc.asset.id == baseline.asset
                        && doc.source.author_revision == baseline.document_revision
                })
        } else {
            state.opened.get(&baseline.asset).is_some_and(|doc| {
                doc.views.contains(&baseline.view)
                    && doc.opened.source.author_revision == baseline.document_revision
            })
        };
        if baseline.project != self.project() || baseline.session != self.session || !valid {
            return Err(conflict("the document view or author revision changed"));
        }
        Ok(())
    }

    pub(super) fn snapshot(&self, opened: &Opened, sequence: u64, view: u64) -> ProjectDocumentSnapshot {
        ProjectDocumentSnapshot {
            asset: opened.asset.clone(),
            baseline: ProjectDocumentBaseline {
                project: self.project(),
                asset: opened.asset.id,
                session: self.session,
                project_revision: ProjectRevision::new(sequence),
                document_revision: opened.source.author_revision,
                view,
                saved: view == 0,
            },
            working: Arc::clone(&opened.working),
            dirty: opened.dirty,
        }
    }

    pub(super) fn attach_view(
        &self,
        state: &mut State,
        opened: Arc<Opened>,
        additional: bool,
    ) -> PortResult<ProjectDocumentSnapshot> {
        let initial_revision = opened.source.author_revision;
        let asset_id = opened.asset.id;
        let project_id = self.manifest().project_id;
        let views = state
            .opened
            .entry(asset_id)
            .or_insert_with(|| DocumentViews {
                opened,
                views: BTreeSet::new(),
                default_view: None,
                history: DocumentHistory::default(),
                diff_journal: DocumentDiffJournal::load_or_new(project_id, asset_id, initial_revision),
            });
        let view = if let Some(view) = views.default_view.filter(|_| !additional) {
            view
        } else {
            let view = state.next_view;
            state.next_view = view
                .checked_add(1)
                .ok_or_else(|| conflict("document view identity exhausted"))?;
            views.views.insert(view);
            if !additional {
                views.default_view = Some(view);
            }
            view
        };
        Ok(self.snapshot(&views.opened, state.author.sequence, view))
    }

    pub(super) async fn verify_image(
        &self,
        expected: BlobId,
        context: &OperationContext,
    ) -> PortResult<()> {
        let storage = self.publisher.storage();
        let actual = if let Some(slot) = self.recovery_head {
            read_recovery_head(storage, slot, context)
                .await
                .map(|found| found.map(|(_, hash)| hash))
        } else {
            read_selected_head(storage, context)
                .await
                .map(|(_, hash)| Some(hash))
        }
        .map_err(|error| port("verify document HEAD", error))?;
        if actual != Some(expected) {
            return Err(conflict("the on-disk document HEAD changed"));
        }
        Ok(())
    }

    pub(super) async fn verify_view_image(
        &self,
        expected: BlobId,
        context: &OperationContext,
    ) -> PortResult<()> {
        // A Native read-only snapshot owns its original physical generation.
        // Adoption as a current Saved preview still uses recheck_saved_document.
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if self.mode == ProjectAccessMode::ReadOnly
            && self.maintenance.is_some()
            && self.recovery_head.is_none()
        {
            return Ok(());
        }
        self.verify_image(expected, context).await
    }

    pub(super) async fn open_selected(
        &self,
        asset: AssetId,
        saved: bool,
        additional: bool,
    ) -> PortResult<ProjectDocumentSnapshot> {
        self.authorize_project_view()?;
        self.check_asset(asset, "asset.view")?;
        let context = OperationContext::default();
        let _generation = self.read_generation()?;
        let (head, image, cached, preview) = {
            let state = self.lock()?;
            if state.pending.as_ref().is_some_and(|p| p.relocating) {
                return Err(busy());
            }
            let cached = state
                .opened
                .get(&asset)
                .filter(|_| !saved)
                .map(|doc| Arc::clone(&doc.opened))
                .or_else(|| {
                    (!saved)
                        .then(|| pending_created(&state, asset))
                        .flatten()
                        .cloned()
                });
            if !saved && cached.is_none() && state.pending.is_some() {
                return Err(busy());
            }
            let preview = state
                .saved_preview
                .as_ref()
                .filter(|doc| {
                    doc.asset.id == asset
                        && (saved
                            || (state.author.author_directory == state.author.saved_directory
                                && state.author.project_metadata
                                    == state.author.saved_project_metadata))
                })
                .cloned();
            let head = if saved { &state.durable } else { &state.author };
            (head.clone(), state.durable_image, cached, preview)
        };
        if let Some(cached) = cached {
            for dependency in &cached.dependencies {
                self.check(dependency)?;
            }
            let mut state = self.lock()?;
            if state.author != head
                || !state
                    .opened
                    .get(&asset)
                    .map(|doc| &doc.opened)
                    .or_else(|| pending_created(&state, asset))
                    .is_some_and(|doc| Arc::ptr_eq(doc, &cached))
            {
                return Err(conflict("document changed during view authorization"));
            }
            return self.attach_view(&mut state, cached, additional);
        }
        self.verify_view_image(image, &context).await?;
        let opened = if let Some(preview) = preview {
            // A clean author root may reuse the same verified Saved body after
            // the exact on-disk generation and current permission checks.
            for dependency in &preview.dependencies {
                self.check(dependency)?;
            }
            preview
        } else {
            let reader = Reader::new(self.publisher.storage(), self.project(), &context);
            let mut limit = DocumentStorageReadBudget::new(OPEN_BYTES, OPEN_RANGES);
            Arc::new(
                self.read_document(&reader, &head, asset, saved, None, &mut limit)
                    .await
                    .map_err(|error| port("open selected document", error))?,
            )
        };
        self.verify_view_image(image, &context).await?;
        let mut state = self.lock()?;
        if (if saved { &state.durable } else { &state.author }) != &head
            || state.durable_image != image
        {
            return Err(conflict("document state changed during open"));
        }
        if state
            .pending
            .as_ref()
            .is_some_and(|p| !saved || p.relocating)
        {
            return Err(busy());
        }
        if saved {
            let snapshot = self.snapshot(&opened, state.durable.saved_through, 0);
            state.saved_preview = Some(opened);
            Ok(snapshot)
        } else {
            self.attach_view(&mut state, opened, additional)
        }
    }

    pub(super) async fn read_document(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        asset: AssetId,
        saved: bool,
        pin: Option<db::AssetRevisionId>,
        limit: &mut DocumentStorageReadBudget,
    ) -> Result<Opened> {
        let saved_entry = reader
            .lookup(
                DocumentDirectorySource::Saved(head.saved_directory),
                asset,
                limit,
            )
            .await?;
        if pin.is_some_and(|pin| saved_entry.and_then(|entry| entry.saved_revision) != Some(pin)) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::TargetNotFound,
                "requested Saved revision is not retained by this document",
            ));
        }
        let entry = if saved || head.author_directory == head.saved_directory {
            saved_entry
        } else {
            reader
                .lookup(
                    DocumentDirectorySource::Author(head.author_directory),
                    asset,
                    limit,
                )
                .await?
        }
        .ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::TargetNotFound,
                "document is absent from the selected directory",
            )
        })?;
        let bytes = reader
            .read_record(entry.metadata, PAGE_LIMIT, limit)
            .await?;
        let (mut metadata, raw) = decode_asset_with_manifest(self.project(), asset, &bytes)?;
        metadata.current_revision = saved_entry.and_then(|entry| entry.saved_revision);
        let adapter = self
            .domains
            .iter()
            .find(|adapter| adapter.supports(&metadata.kind))
            .cloned()
            .ok_or_else(|| unsupported("no domain adapter for the selected document"))?;
        let mut domain_budget = crate::budget::ColdDomainBudget::new();
        domain_budget.prepare_environment(adapter.as_ref())?;
        let body = if let Some(revision) = raw {
            if !adapter.supports_document_pages_for_kind(&metadata.kind) {
                return Err(unsupported("immutable resource has no paged editor"));
            }
            if metadata.current_revision.is_some_and(|pin| pin != revision)
                || entry.saved_revision != Some(revision)
            {
                return Err(damaged("raw resource author and Saved revision differ"));
            }
            let content = self
                .read_imported_document_content(reader, entry, limit)
                .await?;
            domain_budget.work(content.len() as u64)?;
            domain_budget.resident(content.len() as u64)?;
            adapter.validate_resolved_import_manifest(&metadata.kind, &content, &[])?;
            EditablePages::Imported(adapter.encode_document_pages(
                asset,
                &metadata.kind,
                &content,
            )?)
        } else {
            let root = reader.read_document_root(entry, limit).await?;
            let (locations, pages) =
                read_groups(reader, self.project(), asset, root.first_page, limit).await?;
            EditablePages::Stored(Arc::new(PageBody {
                index: root.first_page,
                locations,
                pages,
            }))
        };
        let supplied = limit.usage().requested_bytes;
        domain_budget.work(supplied)?;
        domain_budget.resident(supplied)?;
        let working = adapter.open_document_pages(asset, &metadata.kind, body.pages())?;
        let dependencies = self
            .check_dependencies(reader, head, &working, saved, limit)
            .await?;
        Ok(Opened {
            source: entry,
            asset: metadata,
            adapter,
            body,
            working,
            dependencies,
            dirty: !saved && saved_entry != Some(entry),
        })
    }

    pub(super) fn query_selected(
        &self,
        baseline: ProjectDocumentBaseline,
        query: &crate::ProjectDomainQuery,
        projection: Option<&crate::ProjectDomainProjection>,
    ) -> PortResult<crate::domain_query::DomainQueryResult> {
        self.authorize_document_view(baseline)?;
        let (opened, baseline) = {
            let state = self.lock()?;
            self.check_baseline(baseline, &state)?;
            if baseline.saved {
                (
                    Arc::clone(
                        state
                            .saved_preview
                            .as_ref()
                            .expect("validated Saved preview"),
                    ),
                    baseline,
                )
            } else {
                (
                    Arc::clone(&state.opened[&baseline.asset].opened),
                    ProjectDocumentBaseline {
                        project_revision: ProjectRevision::new(state.author.sequence),
                        ..baseline
                    },
                )
            }
        };
        let result = crate::domain_query::query_selected_document(
            opened.adapter.as_ref(),
            opened.working.as_ref(),
            baseline,
            opened.source.root.digest,
            opened.dirty,
            self.authorize_document_edit(baseline).is_err(),
            query,
            projection,
        )
        .map_err(|error| port("query selected document", error))?;
        self.authorize_document_view(baseline)?;
        Ok(result)
    }

    pub(super) async fn check_dependencies(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        working: &Arc<dyn ProjectDomainWorkingState>,
        saved: bool,
        limit: &mut DocumentStorageReadBudget,
    ) -> Result<Vec<AuthorizationRequirement>> {
        self.check_asset_references(reader, head, working.referenced_assets(), saved, limit)
            .await
    }

    pub(super) async fn check_asset_references(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        references: &[crate::ProjectDomainAssetReference],
        saved: bool,
        limit: &mut DocumentStorageReadBudget,
    ) -> Result<Vec<AuthorizationRequirement>> {
        let mut seen = BTreeSet::new();
        for reference in references {
            let scope = requirement(self.project(), Some(reference.asset), "asset.view")?;
            authorize(&self.metadata.policies, &self.principal, &scope)?;
            let directory = if saved || reference.pinned_revision.is_some() {
                DocumentDirectorySource::Saved(head.saved_directory)
            } else {
                DocumentDirectorySource::Author(head.author_directory)
            };
            let selected = reader.lookup(directory, reference.asset, limit).await?;
            // A restored exact pin is Author-only until SaveAll. Never substitute
            // an Author row for a different selected Saved revision.
            let selected = if !saved && selected.is_none() && reference.pinned_revision.is_some() {
                reader
                    .lookup(
                        DocumentDirectorySource::Author(head.author_directory),
                        reference.asset,
                        limit,
                    )
                    .await?
            } else {
                selected
            };
            let entry = selected.ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::TargetNotFound,
                        "a selected document dependency is absent",
                    )
                })?;
            if reference.pinned_revision.is_some()
                && reference.pinned_revision != entry.saved_revision
            {
                return Err(unsupported(
                    "the selected dependency revision has no retained descriptor",
                ));
            }
            if !saved && reference.pinned_revision.is_some()
                && head.author_directory != head.saved_directory
                && reader.lookup(DocumentDirectorySource::Author(head.author_directory), reference.asset, limit).await?.is_none()
            {
                return Err(ProjectCommandError::new(ProjectErrorCode::TargetNotFound, "引用的资源已从项目中删除"));
            }
            let bytes = reader
                .read_record(entry.metadata, PAGE_LIMIT, limit)
                .await?;
            let record = decode_asset(self.project(), reference.asset, &bytes)?;
            if reference
                .expected_kind
                .as_ref()
                .is_some_and(|kind| *kind != record.kind)
            {
                return Err(invalid("document dependency kind mismatch"));
            }
            seen.insert(scope);
        }
        Ok(seen.into_iter().collect())
    }
}
