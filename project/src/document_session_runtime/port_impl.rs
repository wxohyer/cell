//! Session 对 ProjectDocumentSessionPort 接口的完整实现。

use super::*;

const PREFERENCE_MAX_BYTES: usize = 16 * 1024;

fn preference_path(key: &str) -> PortResult<VirtualPath> {
    if key.is_empty()
        || key.len() > 64
        || !key
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(port(
            "project preference",
            invalid("invalid preference key"),
        ));
    }
    VirtualPath::new(StorageScheme::Project, format!(".cell/editor/{key}.json"))
        .map_err(|error| port("project preference", storage_read_error(error)))
}

impl<S: AsyncStorage> ProjectDocumentSessionPort for Session<S> {
    fn project_trash(&self) -> PortResult<Vec<ProjectTrashItem>> {
        self.authorize_project_view()?;
        self.check(
            &requirement(self.project(), None, "project.resource.restore")
                .map_err(|e| port("list trash", e))?,
        )?;
        Ok(self.lock()?.resource_history.list_trash())
    }
    fn project_resource_history(&self) -> PortResult<ProjectResourceHistory> {
        self.authorize_project_view()?;
        Ok(self.lock()?.resource_history.describe())
    }

    fn maintain_document_storage(
        &self,
    ) -> ProjectSessionFuture<'_, ProjectDocumentMaintenanceReceipt> {
        Box::pin(async {
            self.writer()?;
            let required = requirement(self.project(), None, "project.checkpoint")
                .map_err(|e| port("document maintenance", e))?;
            self.check(&required)?;
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            if let Some(maintenance) = &self.maintenance {
                return maintenance.run();
            }
            Err(port(
                "document maintenance",
                unsupported("backend lacks document reader generation leases"),
            ))
        })
    }

    fn document_maintenance_status(&self) -> Option<ProjectDocumentMaintenanceStatus> {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            self.authorize_project_view().ok()?;
            let required = requirement(self.project(), None, "project.checkpoint").ok()?;
            self.check(&required).ok()?;
            self.maintenance.as_ref()?.status()
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        None
    }

    fn read_project_preference(&self, key: &str) -> ProjectSessionFuture<'_, Option<Vec<u8>>> {
        let path = preference_path(key);
        Box::pin(async move {
            self.authorize_project_view()?;
            let path = path?;
            let storage = self.publisher.storage();
            let metadata = match storage.metadata_async(&path).await {
                Ok(metadata) => metadata,
                Err(cell_storage::StorageError::NotFound(_)) => return Ok(None),
                Err(error) => {
                    return Err(port("read project preference", storage_read_error(error)));
                }
            };
            if metadata.is_directory || metadata.len > PREFERENCE_MAX_BYTES as u64 {
                return Err(port(
                    "read project preference",
                    invalid("invalid preference file size or type"),
                ));
            }
            storage
                .read_if_length_matches_async(&path, metadata.len, &OperationContext::default())
                .await
                .map_err(|error| port("read project preference", storage_read_error(error)))
        })
    }

    fn write_project_preference(&self, key: &str, bytes: Vec<u8>) -> ProjectSessionFuture<'_, ()> {
        let path = preference_path(key);
        Box::pin(async move {
            self.authorize_project_view()?;
            self.writer()?;
            if bytes.len() > PREFERENCE_MAX_BYTES {
                return Err(port(
                    "write project preference",
                    invalid("preference exceeds size limit"),
                ));
            }
            self.publisher
                .storage()
                .write_atomic_async(&path?, &bytes, &OperationContext::default())
                .await
                .map_err(|error| port("write project preference", storage_read_error(error)))
        })
    }

    fn edit_session_id(&self) -> ProjectEditSessionId {
        self.session
    }

    fn registered_domain_names(&self) -> Vec<String> {
        self.domains
            .iter()
            .map(|adapter| adapter.domain().to_string())
            .collect()
    }

    fn manifest(&self) -> &ProjectManifest {
        &self.metadata.manifest
    }

    fn project_manifest(&self, source: ProjectDocumentSource) -> PortResult<ProjectManifest> {
        self.selected_manifest(source)
    }

    fn list_project_documents(
        &self,
        source: ProjectDocumentSource,
        after: Option<AssetId>,
        limit: usize,
    ) -> ProjectSessionFuture<'_, ProjectDocumentList> {
        Box::pin(self.list_documents(source, after, limit))
    }

    fn read_project_document_metadata(
        &self,
        source: ProjectDocumentSource,
        asset: AssetId,
    ) -> ProjectSessionFuture<'_, AssetRecord> {
        Box::pin(self.read_document_metadata(source, asset))
    }

    fn authorize_document_creation(&self, kind: &AssetKind) -> PortResult<()> {
        self.check_document_creation(kind)
    }

    fn prepare_project_command(
        &self,
        expected_revision: ProjectRevision,
        command_id: ProjectCommandId,
        command: ProjectCommand,
    ) -> ProjectSessionFuture<'_, ProjectPreparedCommand> {
        Box::pin(self.prepare_project(expected_revision, command_id, command))
    }

    fn apply_prepared_project_command(
        &self,
        plan: ProjectPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(self.apply_project(plan))
    }

    fn prepare_asset_copy<'a>(
        &'a self,
        source: &'a dyn crate::ProjectSessionPort,
        assets: Vec<AssetId>,
        destination: crate::ProjectEntryRef,
        expected: ProjectRevision,
        command_id: ProjectCommandId,
    ) -> ProjectSessionFuture<'a, ProjectPreparedCommand> {
        Box::pin(async move {
            self.writer()?;
            self.authorize_project_view()?;
            let op = "duplicate resources";
            let requested = assets.iter().copied().collect::<BTreeSet<_>>();
            if requested.is_empty()
                || requested.len() != assets.len()
                || requested.len() > PROJECT_DOCUMENT_IMPORT_MAX_ASSETS
            {
                return Err(port(op, invalid("请选择不重复的资源")));
            }
            if self.current_revision()? != expected {
                return Err(conflict("project changed before copying"));
            }
            for cap in [
                "project.resource.duplicate",
                "project.resource.create",
                "project.resource.import",
            ] {
                self.check(&requirement(self.project(), None, cap).map_err(|e| port(op, e))?)?;
            }
            let selection = assets
                .iter()
                .map(|id| crate::ProjectEntryRef::Asset { id: *id })
                .collect::<Vec<_>>();
            for id in &assets {
                self.authorize_asset_view(*id)?;
                self.check_asset(*id, "project.resource.duplicate")?;
            }
            let context = OperationContext::default();
            let package =
                crate::export_resource_package(source, &selection, context.clone()).await?;
            if package.source.project() != self.project()
                || package.source.project_revision() != expected
            {
                return Err(conflict(
                    "copy source does not belong to the current project revision",
                ));
            }
            self.verify_portable_package_source(&package.source)?;
            let resources = crate::resource_package::document_import::copy_selection(
                self,
                &self.domains,
                &package.bytes,
                destination,
                expected,
                command_id,
                &requested,
                &context,
            )
            .await?;
            self.prepare_project_with_copy(
                expected,
                command_id,
                ProjectCommand::ImportDocumentResources { resources },
                &assets,
            )
            .await
        })
    }

    fn prepare_portable_package_import<'a>(
        &'a self,
        bytes: &'a [u8],
        destination: crate::ProjectEntryRef,
        expected: ProjectRevision,
        command_id: ProjectCommandId,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, ProjectPreparedCommand> {
        Box::pin(async move {
            self.writer()?;
            self.authorize_project_view()?;
            let required = requirement(self.project(), None, "project.resource.import")
                .map_err(|error| port("prepare document package import", error))?;
            self.check(&required)?;
            crate::resource_package::document_import::prepare(
                self,
                &self.domains,
                bytes,
                destination,
                expected,
                command_id,
                context,
            )
            .await
        })
    }

    fn execute_project_command(
        &self,
        expected_revision: ProjectRevision,
        command_id: ProjectCommandId,
        command: ProjectCommand,
    ) -> ProjectSessionFuture<'_, crate::ProjectCommandResult> {
        Box::pin(async move {
            let plan = self
                .prepare_project(expected_revision, command_id, command)
                .await?;
            self.apply_project(plan).await
        })
    }

    fn project_command_result_ticket(
        &self,
        expected_revision: ProjectRevision,
        command_id: ProjectCommandId,
        command: &ProjectCommand,
    ) -> PortResult<ProjectDocumentCommandTicket> {
        self.authorize_project_view()?;
        let document = if let ProjectCommand::ApplySemanticAction { asset, request } = command {
            Some((
                *asset,
                request.expected_revision.ok_or_else(|| {
                    port(
                        "bind document command result",
                        invalid("original document revision is required"),
                    )
                })?,
            ))
        } else {
            None
        };
        self.make_result_ticket(expected_revision, document, command_id, command)
    }

    fn document_command_result_ticket(
        &self,
        baseline: ProjectDocumentBaseline,
        command_id: ProjectCommandId,
        command: &ProjectCommand,
    ) -> PortResult<ProjectDocumentCommandTicket> {
        self.authorize_document_edit(baseline)?;
        self.make_result_ticket(
            baseline.project_revision,
            Some((baseline.asset, baseline.document_revision)),
            command_id,
            command,
        )
    }

    fn query_command_result(
        &self,
        ticket: ProjectDocumentCommandTicket,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandOutcome> {
        Box::pin(self.query_result(ticket))
    }

    fn acknowledge_command_result(
        &self,
        confirmation: ProjectDocumentResultConfirmation,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandAcknowledgement> {
        Box::pin(self.acknowledge_result(results::ResultObservation::Confirmation(confirmation)))
    }

    fn acknowledge_observed_command_result(
        &self,
        result: ProjectCommandResult,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandAcknowledgement> {
        Box::pin(self.acknowledge_result(results::ResultObservation::Result(result)))
    }

    fn access_mode(&self) -> ProjectAccessMode {
        self.mode
    }

    fn current_revision(&self) -> PortResult<ProjectRevision> {
        Ok(ProjectRevision::new(self.lock()?.author.sequence))
    }

    fn state(&self) -> PortResult<ProjectDocumentSessionState> {
        let state = self.lock()?;
        Ok(ProjectDocumentSessionState {
            author: state.author.sequence,
            recovery_synced: state.durable.sequence,
            saved_through: state.durable.saved_through,
            dirty: state.author.author_directory != state.durable.saved_directory
                || state.author.project_metadata != state.durable.saved_project_metadata,
            save_in_flight: state.pending.as_ref().is_some_and(|pending| pending.saving),
            publication_uncertain: state.publication_uncertain
                && !self.publishing.load(Ordering::Acquire),
        })
    }

    fn authorize_project_view(&self) -> PortResult<()> {
        let required = requirement(self.project(), None, "project.view")
            .map_err(|error| port("authorize project view", error))?;
        self.check(&required)
    }

    fn authorize_asset_view(&self, asset: AssetId) -> PortResult<()> {
        self.authorize_project_view()?;
        self.check_asset(asset, "asset.view")
    }

    fn capture_portable_package_source(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
        cursor: Option<crate::ProjectEditCursor>,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ResourcePackageSourceHead> {
        Box::pin(self.capture_document_package_source(project, revision, cursor, context))
    }

    fn verify_portable_package_source(
        &self,
        source: &crate::ResourcePackageSourceEvidence,
    ) -> PortResult<()> {
        self.verify_document_package_source(source)
    }

    fn read_execution_document(
        &self,
        request: crate::ProjectAuthorDocumentRequest,
        pin: Option<db::AssetRevisionId>,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectAuthorDocument> {
        Box::pin(async move {
            const OP: &str = "read document execution source";
            if request.project != self.project() {
                return Err(conflict("execution source belongs to another project"));
            }
            let asset = request.asset;
            self.authorize_asset_view(asset)?;
            let _generation = self.read_generation()?;
            let (head, image, cached) = {
                let state = self.lock()?;
                if state.author.sequence != request.expected_project_revision.value() {
                    return Err(conflict(
                        "author revision changed before execution source read",
                    ));
                }
                if state.pending.as_ref().is_some_and(|p| p.relocating) {
                    return Err(busy());
                }
                let cached = if pin.is_none() {
                    state
                        .opened
                        .get(&asset)
                        .map(|doc| &doc.opened)
                        .or_else(|| pending_created(&state, asset))
                        .cloned()
                } else {
                    None
                };
                if pin.is_none() && cached.is_none() && state.pending.is_some() {
                    return Err(busy());
                }
                (state.author.clone(), state.durable_image, cached)
            };
            let opened = if let Some(opened) = cached {
                opened
            } else {
                self.verify_view_image(image, &context).await?;
                let reader = Reader::new(self.publisher.storage(), self.project(), &context);
                let mut limit = DocumentStorageReadBudget::new(
                    OPEN_BYTES + u64::from(PAGE_LIMIT) * 16,
                    OPEN_RANGES,
                );
                if let Some(raw) = self
                    .read_raw_execution_source(&reader, &head, &request, pin, &mut limit)
                    .await
                    .map_err(|error| port(OP, error))?
                {
                    self.verify_view_image(image, &context).await?;
                    self.authorize_asset_view(asset)?;
                    if self.lock()?.author != head {
                        return Err(conflict(
                            "author source changed during execution source read",
                        ));
                    }
                    return Ok(raw);
                }
                let opened = self
                    .read_document(&reader, &head, asset, pin.is_some(), pin, &mut limit)
                    .await
                    .map_err(|error| port(OP, error))?;
                self.verify_view_image(image, &context).await?;
                Arc::new(opened)
            };
            self.authorize_asset_view(asset)?;
            for dependency in &opened.dependencies {
                self.check(dependency)?;
            }
            let bytes =
                crate::ProjectDocumentBytes::from_working_state(Arc::clone(&opened.working));
            let size = bytes.size_upper_bound() as u64;
            if size > request.max_bytes {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::BudgetExceeded,
                    OP,
                    "document exceeds execution read budget",
                ));
            }
            context
                .check(size)
                .map_err(|error| port(OP, storage_read_error(error)))?;
            if self.lock()?.author != head {
                return Err(conflict(
                    "author source changed during execution source read",
                ));
            }
            Ok(crate::ProjectAuthorDocument {
                project: request.project,
                project_revision: request.expected_project_revision,
                asset,
                saved_revision: opened.asset.current_revision,
                references: opened.working.referenced_assets().to_vec(),
                document: crate::ProjectWorkingCopy {
                    domain: opened.adapter.domain().to_string(),
                    revision: opened.source.author_revision,
                    bytes,
                    dirty: opened.dirty,
                },
            })
        })
    }

    fn raw_document_blob_manifest(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: db::AssetRevisionId,
        expected: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, Option<Vec<db::BlobReference>>> {
        Box::pin(self.exact_blob_manifest(project, asset, revision, expected, context))
    }

    fn read_document_blob(
        &self,
        request: crate::ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectResourceBlob> {
        Box::pin(self.exact_blob(request, context))
    }

    fn authorize_document_view(&self, baseline: ProjectDocumentBaseline) -> PortResult<()> {
        self.authorize_project_view()?;
        self.check_asset(baseline.asset, "asset.view")?;
        let state = self.lock()?;
        self.check_baseline(baseline, &state)?;
        let opened = if baseline.saved {
            state.saved_preview.as_ref()
        } else {
            state.opened.get(&baseline.asset).map(|doc| &doc.opened)
        };
        if let Some(opened) = opened {
            for dependency in &opened.dependencies {
                self.check(dependency)?;
            }
        }
        Ok(())
    }

    fn authorize_document_edit(&self, baseline: ProjectDocumentBaseline) -> PortResult<()> {
        if baseline.saved {
            return Err(conflict("saved preview cannot authorize an author command"));
        }
        self.writer()?;
        self.authorize_document_view(baseline)?;
        self.check_asset(baseline.asset, "project.domain.edit")
    }

    fn recheck_saved_document(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async move {
            if !baseline.saved {
                return Err(conflict("document baseline is not a saved preview"));
            }
            self.authorize_document_view(baseline)?;
            let expected = self.lock()?.durable_image;
            self.verify_image(expected, &OperationContext::default())
                .await
        })
    }

    fn current_document_view(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> PortResult<ProjectDocumentSnapshot> {
        self.authorize_project_view()?;
        self.check_asset(baseline.asset, "asset.view")?;
        let state = self.lock()?;
        let doc = state
            .opened
            .get(&baseline.asset)
            .filter(|doc| {
                baseline.project == self.project()
                    && baseline.session == self.session
                    && !baseline.saved
                    && doc.views.contains(&baseline.view)
            })
            .ok_or_else(|| conflict("document view closed or belongs to another session"))?;
        for dep in &doc.opened.dependencies {
            self.check(dep)?;
        }
        Ok(self.snapshot(&doc.opened, state.author.sequence, baseline.view))
    }

    fn current_open_document(&self, asset: AssetId) -> PortResult<ProjectDocumentSnapshot> {
        self.authorize_project_view()?;
        self.check_asset(asset, "asset.view")?;
        let state = self.lock()?;
        let doc = state
            .opened
            .get(&asset)
            .ok_or_else(|| conflict("document has no resident author projection"))?;
        for dependency in &doc.opened.dependencies {
            self.check(dependency)?;
        }
        Ok(self.snapshot(
            &doc.opened,
            state.author.sequence,
            doc.default_view
                .unwrap_or_else(|| *doc.views.first().unwrap()),
        ))
    }

    fn document_history(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> PortResult<ProjectHistoryState> {
        self.authorize_document_view(baseline)?;
        let state = self.lock()?;
        self.check_baseline(baseline, &state)?;
        if baseline.saved {
            return Err(conflict("Saved preview has no edit history"));
        }
        Ok(state.opened[&baseline.asset].history.state())
    }

    fn document_revision_diffs(
        &self,
        asset: AssetId,
        since_revision: u64,
    ) -> PortResult<DocumentRevisionDiffRange> {
        self.authorize_project_view()?;
        self.check_asset(asset, "asset.view")?;
        let state = self.lock()?;
        let current_project_revision = ProjectRevision::new(state.author.sequence);
        let Some(doc) = state.opened.get(&asset) else {
            return Err(conflict("open the document before querying revision diffs"));
        };
        for dep in &doc.opened.dependencies {
            self.check(dep)?;
        }
        doc.diff_journal
            .query(since_revision, current_project_revision)
            .map_err(|error| port("document revision diffs", error))
    }

    fn open_document(&self, asset: AssetId) -> ProjectSessionFuture<'_, ProjectDocumentSnapshot> {
        Box::pin(self.open_selected(asset, false, false))
    }

    fn open_document_view(
        &self,
        asset: AssetId,
    ) -> ProjectSessionFuture<'_, ProjectDocumentSnapshot> {
        Box::pin(self.open_selected(asset, false, true))
    }

    fn try_close_document_view(&self, baseline: ProjectDocumentBaseline) -> PortResult<()> {
        let mut state = self.lock()?;
        if baseline.project != self.project() || baseline.session != self.session || baseline.saved
        {
            return Err(conflict("foreign document view"));
        }
        let pending = state.pending.is_some();
        let doc = state
            .opened
            .get_mut(&baseline.asset)
            .filter(|doc| doc.views.contains(&baseline.view))
            .ok_or_else(|| conflict("document view is already closed"))?;
        if doc.views.len() > 1 {
            doc.views.remove(&baseline.view);
            if doc.default_view == Some(baseline.view) {
                doc.default_view = None;
            }
        } else if pending {
            return Err(busy());
        } else {
            let retired = state.opened.remove(&baseline.asset);
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            if retired.is_some_and(|doc| !doc.history.steps.is_empty())
                && let Some(maintenance) = &self.maintenance
            {
                maintenance.schedule();
            }
            #[cfg(not(any(target_os = "macos", target_os = "linux")))]
            let _ = retired;
        }
        Ok(())
    }

    fn close_document_view(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async move {
            loop {
                match self.try_close_document_view(baseline) {
                    Err(e) if e.code() == ProjectSessionErrorCode::Busy => {
                        self.flush().await?;
                    }
                    result => return result,
                }
            }
        })
    }

    fn open_saved_document(
        &self,
        asset: AssetId,
    ) -> ProjectSessionFuture<'_, ProjectDocumentSnapshot> {
        Box::pin(self.open_selected(asset, true, false))
    }

    fn query_document(
        &self,
        baseline: ProjectDocumentBaseline,
        query: crate::ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainView> {
        Box::pin(async move {
            match self.query_selected(baseline, &query, None)? {
                crate::domain_query::DomainQueryResult::Full(view) => Ok(view),
                crate::domain_query::DomainQueryResult::Projected(_) => {
                    unreachable!("full query selected")
                }
            }
        })
    }

    fn query_projected_document(
        &self,
        baseline: ProjectDocumentBaseline,
        query: crate::ProjectDomainQuery,
        projection: crate::ProjectDomainProjection,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainProjectedView> {
        Box::pin(async move {
            match self.query_selected(baseline, &query, Some(&projection))? {
                crate::domain_query::DomainQueryResult::Projected(view) => Ok(view),
                crate::domain_query::DomainQueryResult::Full(_) => {
                    unreachable!("projected query selected")
                }
            }
        })
    }

    fn prepare_document_command(
        &self,
        baseline: ProjectDocumentBaseline,
        command_id: ProjectCommandId,
        command: ProjectCommand,
    ) -> ProjectSessionFuture<'_, ProjectDocumentPreparedCommand> {
        Box::pin(self.prepare(baseline, command_id, command))
    }

    fn apply_prepared_document_command(
        &self,
        plan: ProjectDocumentPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandReceipt> {
        Box::pin(self.apply(plan))
    }

    fn flush_document_recovery(&self) -> ProjectSessionFuture<'_, u64> {
        Box::pin(self.flush())
    }

    fn save_document_project(
        &self,
        baseline: ProjectDocumentBaseline,
        command_id: ProjectCommandId,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandReceipt> {
        Box::pin(async move {
            self.flush().await?;
            let plan = self
                .prepare(baseline, command_id, ProjectCommand::SaveAll)
                .await?;
            self.apply(plan).await
        })
    }
}
