//! 文档会话编辑命令准备、变更应用、恢复刷盘与命令依赖校验。

use super::*;

impl<S: AsyncStorage> Session<S> {
    pub(super) async fn prepare(
        &self,
        baseline: ProjectDocumentBaseline,
        command_id: ProjectCommandId,
        command: ProjectCommand,
    ) -> PortResult<ProjectDocumentPreparedCommand> {
        self.authorize_document_edit(baseline)?;
        let _generation = self.read_generation()?;
        let (opened, head, image, replay) = {
            let state = self.lock()?;
            self.check_baseline(baseline, &state)?;
            if state.pending.is_some() {
                return Err(busy());
            }
            check_command(&state, command_id)?;
            let opened = state
                .opened
                .get(&baseline.asset)
                .map(|doc| Arc::clone(&doc.opened))
                .ok_or_else(|| conflict("open the document before preparation"))?;
            let replay = if matches!(command, ProjectCommand::Undo | ProjectCommand::Redo) {
                Some(
                    state.opened[&baseline.asset]
                        .history
                        .select(matches!(command, ProjectCommand::Undo))
                        .map_err(|error| port("prepare document history", error))?,
                )
            } else {
                None
            };
            (opened, state.author.clone(), state.durable_image, replay)
        };
        let context = OperationContext::default();
        self.verify_image(image, &context).await?;
        let ticket = self.make_result_ticket(
            baseline.project_revision,
            Some((baseline.asset, baseline.document_revision)),
            command_id,
            &command,
        )?;
        let mut requirements = BTreeSet::from_iter(opened.dependencies.iter().cloned());
        let changes = command_requirements(self.project(), baseline.asset, &command)
            .map_err(|error| port("authorize document command", error))?;
        for required in changes {
            self.check(&required)?;
            requirements.insert(required);
        }
        let source_revision = ProjectRevision::new(head.sequence);
        let command = EditPreparation {
            context: &context,
            baseline,
            command,
            command_id,
            head,
            image,
            opened,
            replay,
        };
        let (change, changes) = self
            .prepare_change(command, &mut requirements)
            .await
            .map_err(|error| port("prepare document command", error))?;
        Ok(ProjectDocumentPreparedCommand {
            preview: ProjectCommandPreview {
                command_id,
                expected_revision: source_revision,
                affected_assets: changes
                    .iter()
                    .filter_map(|change| match change {
                        ProjectChange::WorkingCopyChanged { asset, .. } => Some(*asset),
                        _ => None,
                    })
                    .collect(),
                changes,
                semantic_mapping: Vec::new(),
                imported_assets: Default::default(),
            },
            requirements: requirements.into_iter().collect(),
            body: Prepared {
                change,
                baseline,
                ticket,
            },
        })
    }

    async fn prepare_change(
        &self,
        input: EditPreparation<'_>,
        requirements: &mut BTreeSet<AuthorizationRequirement>,
    ) -> Result<(PreparedChange, Vec<ProjectChange>)> {
        let EditPreparation {
            context,
            baseline,
            command,
            command_id,
            head,
            image,
            opened,
            replay,
        } = input;
        let mut next = Checkpoint::selected(&head);
        let mut segment = DocumentSegment::new(self.project(), SystemIdGenerator.generate(), 0);
        let (edit, changes) = match command {
            ProjectCommand::ApplySemanticAction { .. }
            | ProjectCommand::Undo
            | ProjectCommand::Redo => {
                let asset = baseline.asset;
                let (body, working, diff, history) = match command {
                    ProjectCommand::ApplySemanticAction { request, .. } => {
                        if request.dry_run {
                            return Err(invalid("use command preparation for a document dry run"));
                        }
                        if request
                            .expected_revision
                            .is_some_and(|revision| revision != baseline.document_revision)
                        {
                            return Err(ProjectCommandError::new(
                                ProjectErrorCode::RevisionConflict,
                                "semantic request revision differs from the document baseline",
                            ));
                        }
                        crate::validate_domain_request(
                            &opened.adapter.document_operation_schema()?,
                            &request,
                        )?;
                        let domain_context = crate::ProjectDomainPrepareContext::new(
                            self.project(),
                            asset,
                            command_id,
                            crate::ProjectEditCursor {
                                session: self.session,
                                seq: head.sequence,
                            },
                        );
                        let change = if opened.adapter.supports_resource_action(&request) {
                            let references = opened
                                .adapter
                                .resource_action_sources(opened.working.as_ref(), &request)?;
                            let reader =
                                Reader::new(self.publisher.storage(), self.project(), context);
                            let sources = self
                                .document_action_sources(&reader, &head, &references, requirements)
                                .await?;
                            opened.adapter.prepare_document_resource_page_changes(
                                baseline.document_revision,
                                &opened.working,
                                opened.body.pages(),
                                &request,
                                &domain_context,
                                &sources,
                            )?
                        } else {
                            opened.adapter.prepare_document_page_changes(
                                asset,
                                baseline.document_revision,
                                &opened.working,
                                opened.body.pages(),
                                &request,
                                &domain_context,
                            )?
                        };
                        if change.splices.is_empty() {
                            if !Arc::ptr_eq(&opened.working, &change.candidate)
                                || !change.result.diff.changes.is_empty()
                                || !change.result.reverse_diff.changes.is_empty()
                            {
                                return Err(invalid("invalid paged no-op proof"));
                            }
                            return Ok((PreparedChange::Noop, Vec::new()));
                        }
                        if change.result.diff.changes.is_empty()
                            || change.result.reverse_diff.changes.is_empty()
                            || change.candidate.schema() != opened.working.schema()
                        {
                            return Err(invalid(
                                "paged edit requires a compatible candidate and complete changes",
                            ));
                        }
                        if matches!(opened.body, EditablePages::Imported(_)) {
                            let revision = opened.asset.current_revision.ok_or_else(|| {
                                damaged("imported document has no Saved revision")
                            })?;
                            let reader =
                                Reader::new(self.publisher.storage(), self.project(), context);
                            let mut limit = DocumentStorageReadBudget::new(OPEN_BYTES, OPEN_RANGES);
                            self.verify_import_replacements(
                                &reader,
                                &head,
                                &BTreeSet::from([(asset, revision)]),
                                &mut limit,
                            )
                            .await?;
                        }
                        let before = opened.body.for_edit(self.project(), asset, &mut segment)?;
                        let (body, mut charge) =
                            before.splice(self.project(), asset, change.splices, &mut segment)?;
                        if body.index.digest == before.index.digest {
                            return Err(invalid(
                                "semantic change leaves the document page index unchanged",
                            ));
                        }
                        let body = Arc::new(body);
                        let diff = change.result.diff;
                        let forward = serde_json::to_vec(&diff)
                            .map_err(|e| invalid(e.to_string()))?
                            .into_boxed_slice();
                        let reverse = serde_json::to_vec(&change.result.reverse_diff)
                            .map_err(|e| invalid(e.to_string()))?
                            .into_boxed_slice();
                        charge.memory = charge
                            .memory
                            .saturating_add(forward.len())
                            .saturating_add(reverse.len())
                            .saturating_add(std::mem::size_of::<HistoryStep>());
                        if !HistoryCharge::default().admits(charge) {
                            return Err(budget(
                                "document history entry exceeds retained byte budget",
                            ));
                        }
                        let step = HistoryStep {
                            before,
                            after: Arc::clone(&body),
                            before_working: Some(Arc::clone(&opened.working)),
                            after_working: Some(Arc::clone(&change.candidate)),
                            forward,
                            reverse,
                            charge,
                        };
                        (
                            body,
                            change.candidate,
                            diff,
                            HistoryChange::Push(Arc::new(step)),
                        )
                    }
                    _ => {
                        let step =
                            replay.ok_or_else(|| invalid("missing document history entry"))?;
                        let (expected, target, cached_working, diff, history) =
                            if matches!(command, ProjectCommand::Undo) {
                                (
                                    &step.after,
                                    &step.before,
                                    step.before_working.as_ref(),
                                    &step.reverse,
                                    HistoryChange::Undo,
                                )
                            } else {
                                (
                                    &step.before,
                                    &step.after,
                                    step.after_working.as_ref(),
                                    &step.forward,
                                    HistoryChange::Redo,
                                )
                            };
                        if !matches!(&opened.body, EditablePages::Stored(body) if body.index == expected.index)
                        {
                            return Err(ProjectCommandError::new(
                                ProjectErrorCode::RevisionConflict,
                                "history source page changed",
                            ));
                        }
                        let working = match cached_working {
                            Some(working) => Arc::clone(working),
                            None => opened.adapter.open_document_pages(
                                asset,
                                &opened.asset.kind,
                                &target.pages,
                            )?,
                        };
                        let diff =
                            serde_json::from_slice(diff).map_err(|e| invalid(e.to_string()))?;
                        (Arc::clone(target), working, diff, history)
                    }
                };
                let first_page = body.index;
                let author_revision = baseline
                    .document_revision
                    .checked_add(1)
                    .ok_or_else(|| invalid("document revision exhausted"))?;
                let root = segment.append_page(
                    &DocumentRootPage {
                        asset,
                        author_revision,
                        first_page,
                    }
                    .encode(self.project())?,
                )?;
                let metadata = if matches!(opened.body, EditablePages::Imported(_)) {
                    let mut record = opened.asset.clone();
                    record.current_revision = None;
                    segment.append_page(&encode_asset(self.project(), &record)?)?
                } else {
                    opened.source.metadata
                };
                let source = DocumentDirectoryEntry {
                    metadata,
                    author_revision,
                    // The id identifies this immutable root when it becomes Saved.
                    saved_revision: Some(SystemIdGenerator.generate()),
                    root,
                    ..opened.source
                };
                let reader = Reader::new(self.publisher.storage(), self.project(), context);
                let mut budget = DocumentStorageReadBudget::new(OPEN_BYTES, OPEN_RANGES);
                next.author = reader
                    .replace_author_entry(
                        head.author_directory,
                        opened.source,
                        source,
                        &mut segment,
                        &mut budget,
                    )
                    .await?;
                let dependencies =
                    if working.referenced_assets() == opened.working.referenced_assets() {
                        opened.dependencies.clone()
                    } else {
                        self.check_new_pins(
                            &reader,
                            &head,
                            opened.working.referenced_assets(),
                            working.referenced_assets(),
                            &mut budget,
                        )
                        .await?;
                        self.check_dependencies(&reader, &head, &working, false, &mut budget)
                            .await?
                    };
                requirements.extend(dependencies.iter().cloned());
                let projected = Arc::new(Opened {
                    source,
                    asset: opened.asset.clone(),
                    adapter: Arc::clone(&opened.adapter),
                    body: EditablePages::Stored(body),
                    working,
                    dependencies,
                    dirty: true,
                });
                let changes = vec![
                    ProjectChange::Semantic {
                        asset,
                        diff,
                        before_author_revision: Some(baseline.document_revision),
                        after_author_revision: Some(author_revision),
                    },
                    ProjectChange::WorkingCopyChanged { asset, dirty: true },
                ];
                (Some((projected, history)), changes)
            }
            ProjectCommand::SaveAll => {
                if baseline.project_revision.value() != head.sequence {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::RevisionConflict,
                        "SaveAll requires the current project baseline",
                    ));
                }
                let reader = Reader::new(self.publisher.storage(), self.project(), context);
                let changes = self
                    .prepare_project_save(&reader, &head, &mut next, requirements)
                    .await?;
                if changes.is_empty() {
                    return Ok((PreparedChange::Noop, changes));
                }
                (None, changes)
            }
            _ => return Err(unsupported("operation has no document-addressed producer")),
        };
        next.sequence = next
            .sequence
            .checked_add(1)
            .ok_or_else(|| invalid("document sequence exhausted"))?;
        let frozen = FrozenMutation {
            head,
            image,
            next,
            segment,
        };
        let prepared = match edit {
            Some((opened, history)) => PreparedChange::Edit {
                frozen,
                opened,
                history,
            },
            None => PreparedChange::Save(frozen),
        };
        Ok((prepared, changes))
    }

    pub(super) async fn apply(
        &self,
        prepared: ProjectDocumentPreparedCommand,
    ) -> PortResult<ProjectDocumentCommandReceipt> {
        let _generation = self.read_generation()?;
        let ProjectDocumentPreparedCommand {
            preview,
            requirements,
            body:
                Prepared {
                    baseline,
                    ticket,
                    change,
                },
        } = prepared;
        self.authorize_document_edit(baseline)?;
        for required in &requirements {
            self.check(required)?;
        }
        let image = self.lock()?.durable_image;
        self.verify_image(image, &OperationContext::default())
            .await?;
        let (save, receipt) = {
            let mut state = self.lock()?;
            self.check_baseline(baseline, &state)?;
            check_command(&state, preview.command_id)?;
            if state.pending.is_some() {
                return Err(busy());
            }
            if state.author.sequence != preview.expected_revision.value()
                || state.durable_image != image
            {
                return Err(conflict(
                    "project directory changed since command preparation",
                ));
            }
            let mut result_baseline = ProjectDocumentBaseline {
                project_revision: preview.expected_revision,
                ..baseline
            };
            let doc = &state.opened[&baseline.asset];
            let mut opened_update = None;
            let (frozen, history) = match change {
                PreparedChange::Noop => (None, doc.history.state()),
                PreparedChange::Edit {
                    frozen,
                    opened,
                    history,
                } => {
                    let mut next_history = doc.history.clone();
                    next_history.apply(history);
                    let history = next_history.state();
                    result_baseline.document_revision = opened.source.author_revision;
                    opened_update = Some((opened, next_history));
                    (Some(frozen), history)
                }
                PreparedChange::Save(frozen) => (Some(frozen), doc.history.state()),
            };
            let save = frozen.is_some() && opened_update.is_none();
            if let Some(frozen) = &frozen {
                result_baseline.project_revision = ProjectRevision::new(frozen.next.sequence);
            }
            let status = if save {
                crate::ProjectCommandStatus::Applied
            } else if frozen.is_some() {
                crate::ProjectCommandStatus::AcceptedInSession
            } else {
                crate::ProjectCommandStatus::Validated
            };
            let result = ProjectCommandResult {
                command_id: preview.command_id,
                status,
                revision: result_baseline.project_revision,
                diff: ProjectDiff {
                    from_revision: preview.expected_revision,
                    to_revision: result_baseline.project_revision,
                    changes: preview.changes,
                    history,
                },
                history,
                diagnostics: Vec::new(),
            };
            if let Some(frozen) = frozen {
                if frozen.image != image || frozen.head != state.author {
                    return Err(conflict("document publication source changed"));
                }
                let publication = frozen
                    .prepare_publication(&state.result_index, ticket, requirements, &result, None)
                    .map_err(|error| port("retain document command result", error))?;
                if let Some((opened, history)) = opened_update {
                    state.author = publication.plan.target().clone();
                    let doc = state
                        .opened
                        .get_mut(&baseline.asset)
                        .expect("validated view");
                    for change in &result.diff.changes {
                        if let ProjectChange::Semantic {
                            asset,
                            diff,
                            before_author_revision: Some(before_rev),
                            after_author_revision: Some(after_rev),
                        } = change
                            && *asset == baseline.asset
                        {
                            doc.diff_journal.record(
                                preview.expected_revision,
                                result_baseline.project_revision,
                                *before_rev,
                                *after_rev,
                                diff,
                            );
                            doc.diff_journal.persist(self.manifest().project_id, baseline.asset);
                        }
                    }
                    doc.opened = opened;
                    doc.history = history;
                }
                state.pending = Some(publication);
            } else {
                remember_noop(&mut state, preview.command_id)?;
            }
            (
                save,
                ProjectDocumentCommandReceipt {
                    baseline: result_baseline,
                    result,
                },
            )
        };
        if save {
            self.flush().await?;
        }
        Ok(receipt)
    }

    pub(super) async fn flush(&self) -> PortResult<u64> {
        let _generation = self.read_generation()?;
        let writer = self.writer()?;
        if self
            .publishing
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(busy());
        }
        let _lane = Publishing(&self.publishing);
        let pending = {
            let mut state = self.lock()?;
            let Some(pending) = state.pending.clone() else {
                return Ok(state.durable.sequence);
            };
            state.publication_uncertain = true;
            pending
        };
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(maintenance) = &self.maintenance {
            for (segment, _) in pending.plan.inventory_entries() {
                maintenance.wait_for_segment(segment)?;
            }
        }
        let context = OperationContext::default();
        let image = pending
            .plan
            .install(&self.publisher, writer, &context)
            .await
            .map_err(|error| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RecoveryRequired,
                    "publish original document command",
                    format!("{}: {error}", pending.command),
                )
            })?;
        let mut state = self.lock()?;
        state.durable = pending.plan.target().clone();
        state.durable_image = image;
        state.author = state.durable.clone();
        state.result_index = Arc::clone(&pending.result_index);
        if let Some((history, manifest)) = state.pending_catalog.take() {
            state.resource_history = history;
            if let Some(manifest) = manifest {
                state.author_manifest = manifest;
            }
        }
        state.settled_commands.clear();
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(maintenance) = &self.maintenance {
            maintenance.published(state.durable.generation, pending.plan.inventory_entries());
        }
        if pending.saving
            && state.durable.author_directory == state.durable.saved_directory
            && state.durable.project_metadata == state.durable.saved_project_metadata
        {
            state.saved_manifest = Arc::clone(&state.author_manifest);
            // HEAD selects the same immutable root; keep the accepted working
            // tree and its page bytes while updating its exact saved identity.
            for doc in state.opened.values_mut().filter(|doc| doc.opened.dirty) {
                let opened = Arc::make_mut(&mut doc.opened);
                opened.asset.current_revision = opened.source.saved_revision;
                opened.dirty = false;
            }
        }
        state.pending = None;
        state.pending_entries = Default::default();
        state.saved_preview = None;
        state.publication_uncertain = false;
        let sequence = state.durable.sequence;
        drop(state);
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if pending.saving
            && let Some(maintenance) = &self.maintenance
        {
            maintenance.schedule();
        }
        Ok(sequence)
    }
}

struct EditPreparation<'a> {
    context: &'a OperationContext,
    baseline: ProjectDocumentBaseline,
    command: ProjectCommand,
    command_id: ProjectCommandId,
    head: DocumentStorageHead,
    image: BlobId,
    opened: Arc<Opened>,
    replay: Option<Arc<HistoryStep>>,
}

pub(super) fn command_requirements(
    project: ProjectId,
    asset: AssetId,
    command: &ProjectCommand,
) -> Result<Vec<AuthorizationRequirement>> {
    let mut requirements = vec![
        requirement(project, None, "project.view")?,
        requirement(project, Some(asset), "asset.view")?,
    ];
    match command {
        ProjectCommand::Undo | ProjectCommand::Redo => {
            requirements.push(requirement(project, Some(asset), "project.domain.edit")?);
        }
        ProjectCommand::ApplySemanticAction { asset: target, .. } if *target == asset => {
            requirements.push(requirement(project, Some(asset), "project.domain.edit")?);
        }
        ProjectCommand::ApplySemanticAction { .. } => {
            return Err(invalid("command asset differs from the selected document"));
        }
        ProjectCommand::SaveAll => {
            requirements.push(requirement(project, None, "project.domain.commit")?);
            requirements.push(requirement(project, Some(asset), "project.domain.commit")?);
        }
        _ => return Err(unsupported("operation has no document-addressed producer")),
    }
    Ok(requirements)
}

pub(super) fn check_command(state: &State, id: ProjectCommandId) -> PortResult<()> {
    if state
        .pending
        .as_ref()
        .is_some_and(|pending| pending.command == id)
    {
        return Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::RecoveryRequired,
            "document command",
            "the original command is awaiting publication",
        ));
    }
    if let Some((_, slot)) = state.result_index.find(id) {
        return Err(ProjectSessionPortError::new(
            if slot.record.is_some() {
                ProjectSessionErrorCode::RevisionConflict
            } else {
                ProjectSessionErrorCode::ResultDetailsExpired
            },
            "document command",
            "the original command is settled; query its original result ticket",
        ));
    }
    if state.settled_commands.contains(&id) {
        return Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::ResultDetailsExpired,
            "document command",
            "the original no-op is already settled",
        ));
    }
    Ok(())
}

// Charge this bounded, revision-local ledger only for commands that actually
// need it. A real publication keeps its own durable result and clears the
// old ledger at flush; it must remain possible even if the no-op ledger is full.
pub(super) fn remember_noop(state: &mut State, id: ProjectCommandId) -> PortResult<()> {
    if state.settled_commands.len() >= 4096 {
        return Err(port(
            "document command",
            budget("document session command identity budget exceeded"),
        ));
    }
    state.settled_commands.insert(id);
    Ok(())
}

pub(super) fn pending_created(state: &State, asset: AssetId) -> Option<&Arc<Opened>> {
    state
        .pending
        .as_ref()?
        .created
        .as_ref()
        .filter(|doc| doc.asset.id == asset)
}
