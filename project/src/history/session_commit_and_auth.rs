//! 项目资源会话的撤销/重做、检查点提交、候选持久化、引用校验、权限授权与错误映射辅助。

use super::*;

impl<S, G> ProjectResourceSession<S, G>
where
    S: AsyncStorage,
    G: IdGenerator + Clone,
{
    #[doc(hidden)]
    pub async fn execute_with_operation_failure(
        &mut self,
        request: &ProjectCommandRequest,
        applied_operations: usize,
    ) -> ProjectCommandResult {
        if self.has_unpublished_edits() {
            return self.failure(
                request,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "durable operation cannot implicitly publish pending session edits",
                ),
            );
        }
        if let Err(error) = self.validate_request(request) {
            return self.failure(request, error);
        }
        let mut next_ids = self.ids.clone();
        let mut change_set = match prepare_resource_change_set(
            &self.state,
            &request.command,
            &request.label,
            request.merge_key.clone(),
            request.principal.principal(),
            &mut next_ids,
        ) {
            Ok(change_set) => change_set,
            Err(error) => return self.failure(request, error),
        };
        if let Err(error) = self.authorize_change_set(&request.principal, &change_set, false) {
            return self.failure(request, error);
        }
        change_set = match self
            .complete_domain_relations(
                &request.principal,
                change_set,
                &cell_storage::OperationContext::default(),
            )
            .await
        {
            Ok(change) => change,
            Err(error) => return self.failure(request, error),
        };
        if request.dry_run {
            return self.validated(request);
        }
        change_set.inject_failure_after(applied_operations);
        let changes = change_set.forward_changes().to_vec();
        match self
            .commit_change_set(request, change_set, next_ids, changes)
            .await
        {
            Ok((revision, changes, history)) => self.applied(request, revision, changes, history),
            Err(error) => self.failure(request, error),
        }
    }

    pub(super) async fn undo(&mut self, request: &ProjectCommandRequest) -> ProjectCommandResult {
        let Some(change_set) = self.history.next_undo() else {
            return self.failure(
                request,
                ProjectCommandError::new(ProjectErrorCode::InvalidRequest, "nothing to undo"),
            );
        };
        if let Err(error) = self.authorize_history_change_set(&request.principal, change_set, true)
        {
            return self.failure(request, error);
        }
        let changes = change_set.reverse_changes().to_vec();
        match self.commit_history_move(request, changes, true).await {
            Ok(_) if request.dry_run => self.validated(request),
            Ok((revision, changes, history)) => self.applied(request, revision, changes, history),
            Err(error) => self.failure(request, error),
        }
    }

    pub(super) async fn redo(&mut self, request: &ProjectCommandRequest) -> ProjectCommandResult {
        let Some(change_set) = self.history.next_redo() else {
            return self.failure(
                request,
                ProjectCommandError::new(ProjectErrorCode::InvalidRequest, "nothing to redo"),
            );
        };
        if let Err(error) = self.authorize_history_change_set(&request.principal, change_set, false)
        {
            return self.failure(request, error);
        }
        let changes = change_set.forward_changes().to_vec();
        match self.commit_history_move(request, changes, false).await {
            Ok(_) if request.dry_run => self.validated(request),
            Ok((revision, changes, history)) => self.applied(request, revision, changes, history),
            Err(error) => self.failure(request, error),
        }
    }

    pub(super) async fn create_checkpoint(
        &mut self,
        request: &ProjectCommandRequest,
        message: &str,
    ) -> ProjectCommandResult {
        let mut ids = self.ids.clone();
        let mut change = match self
            .prepare_checkpoint_change(request, message, &mut ids)
            .await
        {
            Ok(change) => change,
            Err(error) => return self.failure(request, error),
        };
        if request.dry_run {
            return self.validated(request);
        }
        let next_revision = match self.next_revision() {
            Ok(revision) => revision,
            Err(error) => return self.failure(request, error),
        };
        let mut candidate = self.state.clone();
        use db::ReversibleOperation;
        if let Err(error) = change.apply(&mut candidate) {
            return self.failure(request, operation_error(error));
        }
        if let Err(error) = self
            .persist_candidate_objects(
                next_revision,
                &candidate,
                &Default::default(),
                &Default::default(),
                None,
                &change.relation_evidence.objects,
            )
            .await
        {
            return self.failure(request, persistence_error(error));
        }
        self.install_state(candidate, next_revision);
        self.ids = ids;
        self.applied(
            request,
            next_revision,
            change.forward_changes().to_vec(),
            self.history_state(),
        )
    }

    pub(super) async fn commit_change_set(
        &mut self,
        request: &ProjectCommandRequest,
        change_set: ProjectChangeSet,
        next_ids: G,
        changes: Vec<ProjectChange>,
    ) -> Result<(ProjectRevision, Vec<ProjectChange>, ProjectHistoryState), ProjectCommandError>
    {
        self.validate_change_documents(&change_set).await?;
        let principal = &request.principal;
        let change_set = change_set.with_fresh_entry_producer(
            crate::entry_origin::EntryProducer::from_validated_request(
                self.state.catalog.project_id,
                request,
                crate::entry_origin::ProducerKind::DurableCommand,
                None,
            ),
        )?;
        let new_objects = change_set.new_objects();
        let staged_objects = change_set.staged_objects.clone();
        let external = change_set.external_inputs.clone();
        let reviewed_evidence = change_set.relation_evidence.clone();
        let next_revision = self.next_revision()?;
        let mut candidate_state = self.state.clone();
        let prepared_history = self
            .history
            .prepare_execute(&mut candidate_state, change_set)
            .map_err(history_error)?;
        candidate_state
            .retain_published_history(&self.state)
            .map_err(operation_error)?;
        candidate_state.catalog.updated_at = chrono::Utc::now().max(self.state.catalog.updated_at);
        self.bind_settings_manifest(&mut candidate_state, external.as_deref())
            .await?;
        candidate_state.validate().map_err(operation_error)?;
        let evidence = self
            .validate_candidate_relations(
                principal,
                &candidate_state,
                &new_objects,
                &cell_storage::OperationContext::default(),
            )
            .await?;
        if evidence.objects != reviewed_evidence.objects
            || evidence.assets != reviewed_evidence.assets
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "domain relation reads changed after preparation",
            ));
        }
        // Reject a stale complete history plan BEFORE durable publication.
        // Exclusive &mut Session is held through persistence and installation;
        // that path never mutates history, so no late tail can be overwritten.
        require_history_source(&self.history, &prepared_history)?;
        self.persist_candidate_objects(
            next_revision,
            &candidate_state,
            &new_objects,
            &staged_objects,
            external.as_deref(),
            &evidence.objects,
        )
        .await
        .map_err(persistence_error)?;
        self.install_state(candidate_state, next_revision);
        self.history
            .commit_prepared::<ProjectResourceState>(prepared_history);
        self.ids = next_ids;
        Ok((next_revision, changes, self.history_state()))
    }

    pub(super) async fn commit_history_move(
        &mut self,
        request: &ProjectCommandRequest,
        changes: Vec<ProjectChange>,
        undo: bool,
    ) -> Result<(ProjectRevision, Vec<ProjectChange>, ProjectHistoryState), ProjectCommandError>
    {
        let next_revision = self.next_revision()?;
        let mut candidate_state = self.state.clone();
        let changed = if undo {
            self.history.prepare_undo(&mut candidate_state)
        } else {
            self.history.prepare_redo(&mut candidate_state)
        }
        .map_err(history_error)?;
        if !changed {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                if undo {
                    "nothing to undo"
                } else {
                    "nothing to redo"
                },
            ));
        }
        candidate_state
            .retain_published_history(&self.state)
            .map_err(operation_error)?;
        candidate_state.catalog.updated_at = chrono::Utc::now().max(self.state.catalog.updated_at);
        self.bind_settings_manifest(&mut candidate_state, None)
            .await?;
        candidate_state.validate().map_err(operation_error)?;
        let evidence = self
            .validate_candidate_relations(
                &request.principal,
                &candidate_state,
                &Default::default(),
                &cell_storage::OperationContext::default(),
            )
            .await?;
        if request.dry_run {
            return Ok((self.revision, changes, self.history_state()));
        }
        self.persist_candidate_objects(
            next_revision,
            &candidate_state,
            &Default::default(),
            &Default::default(),
            None,
            &evidence.objects,
        )
        .await
        .map_err(persistence_error)?;
        self.install_state(candidate_state, next_revision);
        if undo {
            self.history.commit_undo::<ProjectResourceState>();
        } else {
            self.history.commit_redo::<ProjectResourceState>();
        }
        Ok((next_revision, changes, self.history_state()))
    }

    pub(super) async fn persist_candidate(
        &mut self,
        revision: ProjectRevision,
        candidate: &ProjectResourceState,
    ) -> Result<(), ProjectResourceSessionError> {
        self.persist_candidate_objects(
            revision,
            candidate,
            &Default::default(),
            &Default::default(),
            None,
            &Default::default(),
        )
        .await
    }

    pub(super) async fn persist_candidate_objects(
        &mut self,
        next_revision: ProjectRevision,
        candidate: &ProjectResourceState,
        new_objects: &std::collections::BTreeMap<db::BlobId, Vec<u8>>,
        staged_objects: &std::collections::BTreeMap<db::BlobId, u64>,
        external: Option<&crate::staging::ExternalPublicationInputs>,
        relation_objects: &std::collections::BTreeMap<db::BlobId, u64>,
    ) -> Result<(), ProjectResourceSessionError> {
        candidate.validate()?;
        match commit_resource_state(
            &self.storage,
            self.revision,
            next_revision,
            &self.state,
            candidate,
            new_objects,
            staged_objects,
            external,
            relation_objects,
        )
        .await
        {
            Ok(receipt) => {
                self.last_publication = Some(receipt);
                Ok(())
            }
            Err(error) => {
                self.prepared_publication_fault = Some(match &error {
                    crate::ProjectCommitError::PublishIncomplete { id, .. } => {
                        prepared_outcome::PreparedPublicationFault::Incomplete(*id)
                    }
                    crate::ProjectCommitError::RecoveryRequired { .. } => {
                        prepared_outcome::PreparedPublicationFault::Uncertain
                    }
                    _ => prepared_outcome::PreparedPublicationFault::BeforePublication,
                });
                self.recovery_required |= matches!(
                    error,
                    crate::ProjectCommitError::PublishIncomplete { .. }
                        | crate::ProjectCommitError::RecoveryRequired { .. }
                );
                Err(error.into())
            }
        }
    }

    pub(super) async fn validate_change_documents(
        &self,
        change: &ProjectChangeSet,
    ) -> Result<(), ProjectCommandError> {
        for operation in change.operations() {
            #[cfg(feature = "memory-first-authoring")]
            if let crate::ProjectResourceOperation::ApplyDomainDelta { asset, .. } = operation {
                let _ = self.adapter_for(*asset)?;
            }
            // Metadata-only creation has an implicit initial author document. Check
            // its format now, before publishing an asset the current Head cannot open.
            if let crate::ProjectResourceOperation::SetAsset {
                id, before: None, after: Some(record),
            } = operation
                && record.current_revision.is_none()
                && !change.operations().iter().any(|op| matches!(op,
                    crate::ProjectResourceOperation::SetWorkingCopy { asset, after: Some(_), .. } if asset == id))
                && let Some(adapter) = self.domain_adapters.iter().find(|adapter| adapter.supports(&record.kind))
            {
                let initial = adapter.create_document(*id)?;
                adapter.validate_document(&initial)?;

            }
            if let crate::ProjectResourceOperation::SetWorkingCopy {
                asset,
                after: Some(copy),
                ..
            } = operation
            {
                let kind = self
                    .state
                    .catalog
                    .assets
                    .get(asset)
                    .map(|record| &record.kind)
                    .or_else(|| {
                        change
                            .operations()
                            .iter()
                            .find_map(|operation| match operation {
                                crate::ProjectResourceOperation::SetAsset {
                                    id,
                                    after: Some(record),
                                    ..
                                } if id == asset => Some(&record.kind),
                                _ => None,
                            })
                    });
                if let Some(adapter) = kind.and_then(|kind| {
                    self.domain_adapters
                        .iter()
                        .find(|adapter| adapter.supports(kind))
                }) {
                    adapter.validate_document(&copy.bytes)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn validate_request(&self, request: &ProjectCommandRequest) -> Result<(), ProjectCommandError> {
        #[cfg(feature = "memory-first-authoring")]
        if self.session_discard_pending() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::OperationFailed,
                "explicit discard is active or needs original-request reconciliation",
            ));
        }
        if request.expected_revision != self.revision {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                format!(
                    "expected revision {}, current revision {}",
                    request.expected_revision.value(),
                    self.revision.value()
                ),
            ));
        }
        if self.recovery_required {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RecoveryRequired,
                "project session requires journal recovery before accepting commands",
            ));
        }
        if self.access_mode != ProjectAccessMode::Writable {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                "project resource session is read-only",
            ));
        }
        // Bound only new request metadata; persisted legacy labels remain readable.
        // Labels are navigation/audit text, never a serialized command body.
        const MAX_REQUEST_TEXT_BYTES: usize = 1024;
        if request.label.len() > MAX_REQUEST_TEXT_BYTES
            || request
                .merge_key
                .as_ref()
                .is_some_and(|key| key.len() > MAX_REQUEST_TEXT_BYTES)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "command label and merge key must each fit within 1024 UTF-8 bytes",
            ));
        }
        Ok(())
    }

    pub(super) async fn check_deleted_domain_references(
        &self,
        change: &ProjectChangeSet,
    ) -> Result<(), ProjectCommandError> {
        let deleted: std::collections::BTreeSet<_> = change
            .operations()
            .iter()
            .filter_map(|operation| match operation {
                crate::ProjectResourceOperation::SetAsset {
                    id, after: None, ..
                } => Some(*id),
                _ => None,
            })
            .collect();
        if deleted.is_empty() {
            return Ok(());
        }
        let mut remaining = 256usize * 1024 * 1024;
        // A current catalog may lack a complete domain dependency index. Do not trust absence
        // of an edge as proof that deletion is safe. This internal check returns no source data.
        for record in self
            .state
            .catalog
            .assets
            .values()
            .filter(|asset| !deleted.contains(&asset.id))
        {
            let Some(adapter) = self
                .domain_adapters
                .iter()
                .find(|adapter| adapter.supports(&record.kind))
            else {
                continue;
            };
            let changed_copy =
                change
                    .operations()
                    .iter()
                    .find_map(|operation| match operation {
                        crate::ProjectResourceOperation::SetWorkingCopy {
                            asset, after, ..
                        } if *asset == record.id => Some(after.as_deref()),
                        _ => None,
                    });
            let cached = changed_copy.unwrap_or_else(|| self.state.working_copies.get(&record.id));
            let bytes = if let Some(copy) = cached {
                copy.bytes.as_ref().clone()
            } else if let Some(revision) = record.current_revision {
                let blob = self.state.catalog.revisions[&revision]
                    .blobs
                    .iter()
                    .find(|blob| blob.role == "content")
                    .ok_or_else(|| {
                        ProjectCommandError::new(
                            ProjectErrorCode::InvalidTarget,
                            "domain baseline has no content",
                        )
                    })?;
                if blob.len > remaining as u64 {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::BudgetExceeded,
                        "deletion dependency scan exceeds 256 MiB",
                    ));
                }
                let hex = blob.blob.hex();
                let bytes = crate::external_plan::read_optional(
                    &self.storage,
                    &format!(".cell/objects/{}/{hex}", &hex[..2]),
                )
                .await?
                .ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::InvalidTarget,
                        "domain baseline missing",
                    )
                })?;
                if bytes.len() as u64 != blob.len || db::BlobId::for_bytes(&bytes) != blob.blob {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::InvalidTarget,
                        "domain baseline integrity mismatch",
                    ));
                }
                bytes
            } else {
                continue;
            };
            remaining = remaining.checked_sub(bytes.len()).ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "deletion dependency scan exceeds 256 MiB",
                )
            })?;
            if adapter
                .referenced_assets(&bytes)?
                .iter()
                .any(|reference| deleted.contains(&reference.asset))
            {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::InvalidTarget,
                    "deletion is blocked by an active domain reference",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn referenced_state(&self, change: &ProjectChangeSet, reverse: bool) -> ProjectResourceState {
        let mut state = self.state.clone();
        for operation in change.operations() {
            if let crate::ProjectResourceOperation::ApplyResourceTopology {
                before,
                after,
                bodies,
            } = operation
            {
                let selected = if reverse { before } else { after };
                state.catalog = selected.catalog.clone();
                // 来源端点决定活动身份；原Session已知的较新immutable版本仍可用作精确引用材料。
                for (&revision, record) in &self.state.catalog.revisions {
                    state
                        .catalog
                        .revisions
                        .entry(revision)
                        .or_insert_with(|| record.clone());
                }
                for body in bodies {
                    match if reverse { &body.before } else { &body.after } {
                        Some(copy) => {
                            state.working_copies.insert(body.owner, copy.clone());
                        }
                        None => {
                            state.working_copies.remove(&body.owner);
                        }
                    }
                }
                state
                    .working_copies
                    .retain(|owner, _| state.catalog.assets.contains_key(owner));
            }
            if let crate::ProjectResourceOperation::SetAsset { id, before, after } = operation {
                match if reverse { before } else { after } {
                    Some(record) => {
                        state.catalog.assets.insert(*id, *record.clone());
                    }
                    None => {
                        state.catalog.assets.remove(id);
                    }
                }
            }
            if let crate::ProjectResourceOperation::SetRevisionRecord { id, before, after } =
                operation
            {
                match if reverse { before } else { after } {
                    Some(record) => {
                        state.catalog.revisions.insert(*id, *record.clone());
                    }
                    None => {
                        state.catalog.revisions.remove(id);
                    }
                }
            }
        }
        state
    }

    pub(super) fn check_reference_changes(
        &self,
        principal: &PrincipalContext,
        change: &ProjectChangeSet,
        reverse: bool,
    ) -> Result<Vec<DomainReferenceChange>, ProjectCommandError> {
        let state = self.referenced_state(change, reverse);
        let mut records = Vec::new();
        if change.operations().iter().any(|operation| {
            matches!(
                operation,
                crate::ProjectResourceOperation::ApplyResourceTopology { .. }
            )
        }) {
            // 拓扑正反方向均检查真实目标作者；剩余资源不能引用已被移除的活动对象。
            for (owner, copy) in &state.working_copies {
                let Some(record) = state.catalog.assets.get(owner) else {
                    continue;
                };
                let mut adapters = self
                    .domain_adapters
                    .iter()
                    .filter(|adapter| adapter.supports(&record.kind));
                let adapter = adapters.next().ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::Unsupported,
                        "topology reference domain missing",
                    )
                })?;
                if adapters.next().is_some() {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::Unsupported,
                        "topology reference domain ambiguous",
                    ));
                }
                let reads = crate::transaction::validate_domain_reference_details(
                    &state,
                    principal,
                    adapter.as_ref(),
                    &copy.bytes,
                )?;
                records.push(DomainReferenceChange {
                    source: *owner,
                    role: format!("domain:{}", adapter.domain()),
                    targets: reads
                        .into_iter()
                        .map(|reference| (reference.asset, reference.pinned_revision))
                        .collect(),
                });
            }
        }
        for operation in change.operations() {
            if let crate::ProjectResourceOperation::SetWorkingCopy {
                asset,
                before,
                after,
            } = operation
            {
                let Some(copy) = (if reverse { before } else { after }) else {
                    continue;
                };
                let Some(record) = state.catalog.assets.get(asset) else {
                    continue;
                };
                if let Some(adapter) = self
                    .domain_adapters
                    .iter()
                    .find(|adapter| adapter.supports(&record.kind))
                {
                    let reads = crate::transaction::validate_domain_reference_details(
                        &state,
                        principal,
                        adapter.as_ref(),
                        &copy.bytes,
                    )?;
                    records.push(DomainReferenceChange {
                        source: *asset,
                        role: format!("domain:{}", adapter.domain()),
                        targets: reads
                            .into_iter()
                            .map(|reference| (reference.asset, reference.pinned_revision))
                            .collect(),
                    });
                }
            }
        }
        Ok(records)
    }

    pub(super) fn complete_domain_dependencies(
        &self,
        principal: &PrincipalContext,
        mut change: ProjectChangeSet,
    ) -> Result<ProjectChangeSet, ProjectCommandError> {
        let references = self.check_reference_changes(principal, &change, false)?;
        let before = change
            .operations()
            .iter()
            .rev()
            .find_map(|operation| match operation {
                crate::ProjectResourceOperation::SetDependencies { after, .. } => {
                    Some(after.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| self.state.catalog.dependencies.clone());
        let mut after = before.clone();
        let mut reads = std::collections::BTreeSet::new();
        for DomainReferenceChange {
            source,
            role,
            targets,
        } in references
        {
            after.retain(|edge| !(edge.source == source && edge.role == role));
            after.extend(targets.iter().map(|(target, revision)| db::DependencyEdge {
                source,
                target: *target,
                pinned_revision: *revision,
                role: role.clone(),
            }));
            reads.extend(targets.into_iter().map(|(asset, _)| asset));
        }
        if before != after {
            change.append_operation(crate::ProjectResourceOperation::SetDependencies {
                before,
                after,
            });
        }
        Ok(change.with_source_reads(&self.state.catalog, reads))
    }

    pub(super) fn authorize_history_change_set(
        &self,
        principal: &PrincipalContext,
        change_set: &ProjectChangeSet,
        reverse: bool,
    ) -> Result<(), ProjectCommandError> {
        for change in change_set.forward_changes() {
            if let ProjectChange::ProjectSettingsChanged { before, after } = change {
                self.authorize_settings_main(principal, before.main)?;
                self.authorize_settings_main(principal, after.main)?;
            }
        }
        self.check_reference_changes(principal, change_set, reverse)?;
        for requirement in change_set.requirements_for_history(&self.state.catalog, reverse) {
            self.authorize_requirement(principal, &requirement)?;
        }
        Ok(())
    }

    pub(super) fn authorize_change_set(
        &self,
        principal: &PrincipalContext,
        change_set: &ProjectChangeSet,
        reverse: bool,
    ) -> Result<(), ProjectCommandError> {
        for change in change_set.forward_changes() {
            if let ProjectChange::ProjectSettingsChanged { before, after } = change {
                self.authorize_settings_main(principal, before.main)?;
                self.authorize_settings_main(principal, after.main)?;
            }
        }
        self.check_reference_changes(principal, change_set, reverse)?;
        for requirement in change_set.authorization_requirements(reverse) {
            self.authorize_requirement(principal, requirement)?;
        }
        Ok(())
    }
    pub(super) fn authorize_requirement(
        &self,
        principal: &PrincipalContext,
        requirement: &crate::AuthorizationRequirement,
    ) -> Result<(), ProjectCommandError> {
        let decision = self
            .state
            .catalog
            .policies
            .authorize(AuthorizationRequest::new(
                principal,
                &requirement.capability,
                &requirement.scope,
            ));
        if decision.is_allowed() {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                format!(
                    "permission denied for {} on {}",
                    requirement.capability, requirement.scope
                ),
            ))
        }
    }

    pub(super) fn authorize(
        &self,
        principal: &PrincipalContext,
        capability: &str,
    ) -> Result<(), ProjectCommandError> {
        let capability = capability.parse::<CapabilityId>().map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
        })?;
        let scope = project_scope(self.state.catalog.project_id)?;
        let request = AuthorizationRequest::new(principal, &capability, &scope);
        let decision = self.state.catalog.policies.authorize(request);
        if decision.is_allowed() {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                format!("permission denied for {capability} on {scope}"),
            ))
        }
    }

    pub(super) fn next_revision(&self) -> Result<ProjectRevision, ProjectCommandError> {
        self.revision.next().map_err(|_| {
            ProjectCommandError::new(
                ProjectErrorCode::RevisionOverflow,
                "project revision overflow",
            )
        })
    }

    pub(super) fn validated(&self, request: &ProjectCommandRequest) -> ProjectCommandResult {
        ProjectCommandResult {
            command_id: request.command_id,
            status: ProjectCommandStatus::Validated,
            revision: self.revision,
            diff: crate::ProjectDiff::empty(self.revision, self.history_state()),
            history: self.history_state(),
            diagnostics: Vec::new(),
        }
    }

    pub(super) fn applied(
        &self,
        request: &ProjectCommandRequest,
        revision: ProjectRevision,
        changes: Vec<ProjectChange>,
        history: ProjectHistoryState,
    ) -> ProjectCommandResult {
        ProjectCommandResult {
            command_id: request.command_id,
            status: ProjectCommandStatus::Applied,
            revision,
            diff: crate::ProjectDiff {
                from_revision: ProjectRevision::new(revision.value() - 1),
                to_revision: revision,
                changes,
                history,
            },
            history,
            diagnostics: Vec::new(),
        }
    }

    pub(super) fn failure(
        &self,
        request: &ProjectCommandRequest,
        error: ProjectCommandError,
    ) -> ProjectCommandResult {
        let status = match error.code {
            ProjectErrorCode::RevisionConflict => ProjectCommandStatus::Conflict,
            ProjectErrorCode::Unsupported => ProjectCommandStatus::Unsupported,
            _ => ProjectCommandStatus::Rejected,
        };
        ProjectCommandResult {
            command_id: request.command_id,
            status,
            revision: self.revision,
            diff: crate::ProjectDiff::empty(self.revision, self.history_state()),
            history: self.history_state(),
            diagnostics: vec![ProjectDiagnostic::new(error.code, error.message)],
        }
    }
}

pub(super) fn history_state(history: &OperationHistory<ProjectChangeSet>) -> ProjectHistoryState {
    ProjectHistoryState {
        can_undo: history.can_undo(),
        can_redo: history.can_redo(),
        undo_len: history.undo_len(),
        redo_len: history.redo_len(),
    }
}

pub(super) fn require_atomic_replace(
    capabilities: StorageCapabilities,
) -> Result<(), ProjectResourceSessionError> {
    if capabilities.read_only || !capabilities.atomic_replace {
        Err(ProjectResourceSessionError::AtomicReplaceRequired)
    } else {
        Ok(())
    }
}

pub(super) fn project_scope(project: db::ProjectId) -> Result<ScopePath, ProjectCommandError> {
    "project"
        .parse::<ScopePath>()
        .and_then(|scope| scope.child(project.to_string()))
        .map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
        })
}

/// A root match is a preparation-source check, not a second author Revision.
/// Call only before acceptance; callers then keep exclusive history access until
/// the infallible prepared root installation.
pub(super) fn require_history_source(
    history: &OperationHistory<ProjectChangeSet>,
    prepared: &db::operation_history::PreparedHistoryExecution<ProjectChangeSet>,
) -> Result<(), ProjectCommandError> {
    if history.matches_prepared(prepared) {
        return Ok(());
    }
    Err(ProjectCommandError::new(
        ProjectErrorCode::RevisionConflict,
        "history root changed after preparation; reconcile before accepting",
    ))
}

pub(super) fn history_error<E: std::error::Error>(error: OperationHistoryError<E>) -> ProjectCommandError {
    match error {
        OperationHistoryError::OperationTooLarge { estimated, limit } => ProjectCommandError::new(
            ProjectErrorCode::InvalidRequest,
            format!("operation history size {estimated} exceeds budget {limit}"),
        ),
        OperationHistoryError::Operation(error) => {
            ProjectCommandError::new(ProjectErrorCode::OperationFailed, error.to_string())
        }
    }
}

pub(super) fn operation_error(error: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::OperationFailed, error.to_string())
}

pub(super) fn persistence_error(error: ProjectResourceSessionError) -> ProjectCommandError {
    let code = match &error {
        ProjectResourceSessionError::Commit(crate::ProjectCommitError::ReadAdmission(
            crate::ProjectReadAdmissionError::BudgetExceeded
            | crate::ProjectReadAdmissionError::Overflow,
        )) => ProjectErrorCode::BudgetExceeded,
        ProjectResourceSessionError::Commit(crate::ProjectCommitError::ReadAdmission(
            crate::ProjectReadAdmissionError::Unavailable,
        )) => ProjectErrorCode::Unsupported,
        ProjectResourceSessionError::Commit(crate::ProjectCommitError::PreconditionConflict {
            ..
        }) => ProjectErrorCode::RevisionConflict,
        ProjectResourceSessionError::Commit(
            crate::ProjectCommitError::PublishIncomplete { .. }
            | crate::ProjectCommitError::RecoveryRequired { .. },
        ) => ProjectErrorCode::RecoveryRequired,
        _ => ProjectErrorCode::OperationFailed,
    };
    ProjectCommandError::new(code, error.to_string())
}
