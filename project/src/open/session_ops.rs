//! `DesktopProjectSession` 的核心会话操作：打开、命令调度、撤销重做与写租约管理。

use super::*;

impl DesktopProjectSession {
    #[cfg(feature = "memory-first-authoring")]
    pub(super) fn discard_session_edits_internal(
        &self,
        command_id: ProjectCommandId,
        label: String,
        project: db::ProjectId,
        expected_revision: ProjectRevision,
        expected_cursor: crate::ProjectEditCursor,
        reconcile_only: bool,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionDiscardResult> {
        Box::pin(async move {
            let reconcile = self
                .import_resource("discard all session edits", false)?
                .session_save_needs_reconciliation();
            if !reconcile {
                self.ensure_discovery_write_ready()
                    .map_err(|e| desktop_port_error("discard all session edits", e))?;
            }
            let request = ProjectCommandRequest {
                command_id,
                label,
                expected_revision,
                principal: self.principal.clone(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::DiscardAllSessionEdits,
            };
            let frozen = {
                let mut resource = self.import_resource("discard all session edits", false)?;
                if resource.session_save_in_progress() {
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "discard all session edits",
                        "another frozen publication is active",
                    ));
                }
                let frozen = if reconcile_only {
                    resource.freeze_session_discard_reconciliation(
                        &request,
                        project,
                        expected_cursor,
                    )
                } else {
                    resource.freeze_session_discard(&request, project, expected_cursor)
                };
                match frozen {
                    Err(result) => {
                        return Ok(crate::ProjectSessionDiscardResult {
                            command: result.command,
                            from: expected_cursor,
                            to: resource.edit_cursor(),
                        });
                    }
                    Ok(None) => unreachable!("discard always freezes or validates"),
                    Ok(Some(frozen)) => frozen,
                }
            };
            let storage = DesktopFsStorage::builder()
                .mount(StorageScheme::Project, &self.root)
                .build()
                .map_err(|e| {
                    ProjectSessionPortError::new(
                        ProjectSessionErrorCode::StorageUnavailable,
                        "discard all session edits",
                        e.to_string(),
                    )
                })?;
            let completed = frozen.publish(&storage).await;
            let mut resource = self.import_resource("discard all session edits", false)?;
            let result = resource.complete_session_discard(completed, expected_cursor);
            if result.command.status == crate::ProjectCommandStatus::Applied {
                self.external
                    .lock()
                    .map_err(|_| {
                        desktop_port_error(
                            "discard all session edits",
                            DesktopProjectCommandError::Poisoned,
                        )
                    })?
                    .acknowledge(
                        resource
                            .last_publication()
                            .expect("discard publication receipt"),
                    );
            }
            Ok(result)
        })
    }

    pub(super) fn import_resource(
        &self,
        operation: &'static str,
        check_external: bool,
    ) -> Result<
        std::sync::MutexGuard<'_, ProjectResourceSession<DesktopFsStorage>>,
        ProjectSessionPortError,
    > {
        if check_external {
            self.ensure_discovery_write_ready()
                .map_err(|e| desktop_port_error(operation, e))?;
        } else {
            if self.access_mode == ProjectAccessMode::ReadOnly {
                return Err(desktop_port_error(
                    operation,
                    DesktopProjectCommandError::ReadOnly,
                ));
            }
            if let Some(message) = self._lease.as_ref().and_then(|lease| match lease.lock() {
                Ok(held) => held.health_error(),
                Err(_) => Some("writer lease poisoned".into()),
            }) {
                return Err(desktop_port_error(
                    operation,
                    DesktopProjectCommandError::LeaseUnhealthy(message),
                ));
            }
        }
        self.resource
            .lock()
            .map_err(|_| desktop_port_error(operation, DesktopProjectCommandError::Poisoned))
    }
    pub(super) fn ensure_discovery_write_ready(&self) -> Result<(), DesktopProjectCommandError> {
        if self.access_mode == ProjectAccessMode::ReadOnly {
            return Err(DesktopProjectCommandError::ReadOnly);
        }
        if let Some(message) = self._lease.as_ref().and_then(|lease| match lease.lock() {
            Ok(held) => held.health_error(),
            Err(_) => Some("writer lease poisoned".into()),
        }) {
            return Err(DesktopProjectCommandError::LeaseUnhealthy(message));
        }
        let external = self.poll_external_changes()?;
        if external != ProjectExternalChangeState::Unchanged {
            return Err(DesktopProjectCommandError::ExternalChangesPending(external));
        }
        Ok(())
    }

    pub(super) fn ensure_settings_write_ready(
        &self,
        command: &ProjectCommand,
    ) -> Result<(), DesktopProjectCommandError> {
        if !matches!(command, ProjectCommand::RefreshProjectSettings { .. }) {
            return self.ensure_discovery_write_ready();
        }
        // Only the exact Manifest candidate may pass. Unrelated external files remain blocked.
        let resource = self
            .import_resource("project settings", false)
            .map_err(|e| {
                DesktopProjectCommandError::Command(crate::ProjectCommandError::new(
                    crate::ProjectErrorCode::PermissionDenied,
                    e.to_string(),
                ))
            })?;
        let pending = self
            .external
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?
            .poll(resource.has_uncommitted_changes())?;
        match &pending {
            ProjectExternalChangeState::Unchanged => Ok(()),
            ProjectExternalChangeState::ReloadAvailable { paths }
            | ProjectExternalChangeState::Conflict { paths }
                if paths.iter().all(|p| p == "project.json") =>
            {
                Ok(())
            }
            _ => Err(DesktopProjectCommandError::ExternalChangesPending(pending)),
        }
    }

    pub async fn open(
        root: impl AsRef<Path>,
        access_mode: ProjectAccessMode,
    ) -> Result<Self, DesktopProjectOpenError> {
        Self::open_with_read_admission(root, access_mode, None).await
    }
    pub async fn open_with_read_admission(
        root: impl AsRef<Path>,
        access_mode: ProjectAccessMode,
        read_admission: Option<crate::ProjectReadAdmissionHandle>,
    ) -> Result<Self, DesktopProjectOpenError> {
        Self::open_with_domains(root, access_mode, read_admission, Vec::new()).await
    }
    pub(crate) async fn open_with_domains(
        root: impl AsRef<Path>,
        access_mode: ProjectAccessMode,
        read_admission: Option<crate::ProjectReadAdmissionHandle>,
        domains: Vec<std::sync::Arc<dyn crate::ProjectDomainAdapter>>,
    ) -> Result<Self, DesktopProjectOpenError> {
        if read_admission.is_some() && access_mode != ProjectAccessMode::ReadOnly {
            return Err(crate::ProjectReadAdmissionError::Unavailable.into());
        }
        let workspace = open_workspace_read(root.as_ref(), read_admission.as_ref())?;
        // The bootstrap only discovers identity and topology. Own the shared
        // project mount before reading HEAD or preparing any physical write.
        let mount = || match access_mode {
            ProjectAccessMode::Writable => DesktopFsStorage::builder()
                .mount(StorageScheme::Project, workspace.layout().root())
                .build(),
            ProjectAccessMode::ReadOnly => DesktopFsStorage::builder()
                .mount_read_only(StorageScheme::Project, workspace.layout().root())
                .build(),
        };
        #[cfg(feature = "memory-first-authoring")]
        let storage = post_save_gc::open_mount(workspace.layout().root(), mount)?;
        #[cfg(not(feature = "memory-first-authoring"))]
        let storage = mount()?;
        let before_manifest = read_open_image(
            &workspace.layout().manifest_path(),
            crate::ProjectReadAdmissionPhase::WorkspaceManifestBytes,
            read_admission.as_ref(),
            Some(64 * 1024),
        )?;
        let before_head = read_open_image(
            &workspace
                .layout()
                .root()
                .join(crate::publication::PROJECT_HEAD_PATH),
            crate::ProjectReadAdmissionPhase::HeadBytes,
            read_admission.as_ref(),
            Some(1024 * 1024),
        )?;
        let lease = match access_mode {
            ProjectAccessMode::ReadOnly => None,
            ProjectAccessMode::Writable => Some(std::sync::Arc::new(Mutex::new(
                ProjectWriteLease::acquire(workspace.layout(), workspace.manifest().project_id)?,
            ))),
        };
        if read_open_image(
            &workspace.layout().manifest_path(),
            crate::ProjectReadAdmissionPhase::WorkspaceManifestBytes,
            read_admission.as_ref(),
            Some(64 * 1024),
        )? != before_manifest
            || read_open_image(
                &workspace
                    .layout()
                    .root()
                    .join(crate::publication::PROJECT_HEAD_PATH),
                crate::ProjectReadAdmissionPhase::HeadBytes,
                read_admission.as_ref(),
                Some(1024 * 1024),
            )? != before_head
        {
            return Err(
                ProjectResourceSessionError::Command(crate::ProjectCommandError::new(
                    crate::ProjectErrorCode::RevisionConflict,
                    "project changed while acquiring writer lease",
                ))
                .into(),
            );
        }
        let guard = lease
            .as_ref()
            .map(|lease| crate::ProjectReferenceWriterGuard::native(lease.clone()));
        let authority = ProjectResourceSession::open_with_domains(
            storage,
            access_mode,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            domains,
            guard,
        )
        .await?;
        let project = workspace.manifest().project_id;
        if authority.state().catalog.project_id != project {
            return Err(DesktopProjectOpenError::ProjectIdentityMismatch {
                manifest: project,
                catalog: authority.state().catalog.project_id,
            });
        }
        let settings = authority.reference_settings().ok_or_else(|| {
            ProjectResourceSessionError::Command(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "project settings missing",
            ))
        })?;
        let mut manifest = ProjectManifest::new(project, &settings.name);
        manifest.apply_settings(&settings);
        manifest.created_at = authority.state().catalog.created_at;
        manifest.updated_at = authority.state().catalog.updated_at;
        let canonical_root = workspace.layout().root().canonicalize()?;
        let mut external = DesktopProjectWatcher::new(&canonical_root)?;
        external.initialize_from_publication(
            authority
                .last_publication()
                .expect("validated reference HEAD"),
        );
        Ok(Self {
            root: canonical_root,
            manifest,
            access_mode,
            principal: local_principal(project, "desktop"),
            #[cfg(feature = "memory-first-authoring")]
            retry_collection_on_close: (access_mode == ProjectAccessMode::Writable
                && authority.revision().value() > 1)
                .into(),
            resource: Mutex::new(authority),
            command_ids: Mutex::new(SystemIdGenerator),
            external: Mutex::new(external),
            _lease: lease,
            read_admission,
        })
    }

    pub(crate) fn read_admission_handle(&self) -> Option<&crate::ProjectReadAdmissionHandle> {
        self.read_admission.as_ref()
    }

    /// Adopt only the authority consumed from an exact creation proof. The
    /// provider passes its continuously held (possibly relocated) lease;
    /// this path neither opens/restarts HEAD nor acquires another writer.
    pub(crate) fn adopt_confirmed_creation(
        root: &Path,
        authority: ProjectResourceSession<DesktopFsStorage>,
        lease: std::sync::Arc<Mutex<ProjectWriteLease>>,
    ) -> Result<Self, DesktopProjectOpenError> {
        let canonical_root = root.canonicalize()?;
        let project = authority.state().catalog.project_id;
        {
            let mut held = lease.lock().map_err(|_| {
                ProjectResourceSessionError::Command(crate::ProjectCommandError::new(
                    crate::ProjectErrorCode::RecoveryRequired,
                    "creation writer lease poisoned",
                ))
            })?;
            if held.record().project_id != project
                || held.path() != canonical_root.join(".cell/session.lock")
            {
                return Err(
                    ProjectResourceSessionError::Command(crate::ProjectCommandError::new(
                        crate::ProjectErrorCode::RecoveryRequired,
                        "creation writer lease target changed",
                    ))
                    .into(),
                );
            }
            held.heartbeat()?;
        }
        let settings = authority.reference_settings().ok_or_else(|| {
            ProjectResourceSessionError::Command(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "confirmed creation settings missing",
            ))
        })?;
        let mut manifest = ProjectManifest::new(project, &settings.name);
        manifest.apply_settings(&settings);
        manifest.created_at = authority.state().catalog.created_at;
        manifest.updated_at = authority.state().catalog.updated_at;
        let mut external = DesktopProjectWatcher::new(&canonical_root)?;
        let receipt = authority.last_publication().ok_or_else(|| {
            ProjectResourceSessionError::Command(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::RecoveryRequired,
                "confirmed creation receipt missing",
            ))
        })?;
        external.initialize_from_publication(receipt);
        Ok(Self {
            root: canonical_root,
            manifest,
            access_mode: ProjectAccessMode::Writable,
            principal: local_principal(project, "desktop"),
            resource: Mutex::new(authority),
            command_ids: Mutex::new(SystemIdGenerator),
            external: Mutex::new(external),
            _lease: Some(lease),
            #[cfg(feature = "memory-first-authoring")]
            retry_collection_on_close: false.into(),
            read_admission: None,
        })
    }
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }

    pub const fn access_mode(&self) -> ProjectAccessMode {
        self.access_mode
    }

    pub fn current_explorer_snapshot(&self) -> ProjectExplorerSnapshot {
        let resource = self
            .resource
            .lock()
            .expect("project resource session poisoned");
        project_explorer_snapshot_from_resource_state(
            &self.manifest,
            resource.state(),
            resource.revision(),
            self.access_mode == ProjectAccessMode::ReadOnly,
        )
    }

    pub fn current_browser_snapshot(
        &self,
        location: Option<&ProjectEntryRef>,
    ) -> Result<ProjectExplorerSnapshot, ProjectBrowserQueryError> {
        let resource = self
            .resource
            .lock()
            .expect("project resource session poisoned");
        project_browser_snapshot_from_resource_state(
            &self.manifest,
            resource.state(),
            resource.revision(),
            self.access_mode == ProjectAccessMode::ReadOnly,
            location,
        )
    }

    pub fn history_state(&self) -> ProjectHistoryState {
        self.resource
            .lock()
            .expect("project resource session poisoned")
            .history_state()
    }

    pub fn current_catalog(&self) -> ResourceCatalog {
        self.resource
            .lock()
            .expect("project resource session poisoned")
            .state()
            .catalog
            .clone()
    }

    /// Current typed-editor input: working copy first, then saved Blob, then initial document.
    /// This read never creates a working copy. Saved-only/initial documents use revision 0.
    /// Available to managed read-only sessions when their domain adapter is registered.
    pub fn read_domain_document(
        &self,
        asset: db::AssetId,
    ) -> Result<crate::ProjectWorkingCopy, ProjectSessionPortError> {
        let resource = self.resource.lock().map_err(|_| {
            desktop_port_error("read domain document", DesktopProjectCommandError::Poisoned)
        })?;
        pollster::block_on(resource.read_domain_document(&self.principal, asset)).map_err(|error| {
            ProjectSessionPortError::from_command("read domain document", error.code, error.message)
        })
    }

    pub fn working_copy(&self, asset: db::AssetId) -> Option<crate::ProjectWorkingCopy> {
        self.resource
            .lock()
            .expect("project resource session poisoned")
            .state()
            .working_copies
            .get(&asset)
            .cloned()
    }

    pub fn revision(&self) -> ProjectRevision {
        self.resource
            .lock()
            .expect("project resource session poisoned")
            .revision()
    }

    pub fn execute_command(
        &self,
        command: ProjectCommand,
        label: impl Into<String>,
    ) -> Result<ProjectCommandResult, DesktopProjectCommandError> {
        self.execute_command_with_merge(command, label, None)
    }

    pub fn execute_command_with_merge(
        &self,
        command: ProjectCommand,
        label: impl Into<String>,
        merge_key: Option<String>,
    ) -> Result<ProjectCommandResult, DesktopProjectCommandError> {
        self.execute_bound_command(command, label, merge_key, None)
    }

    pub fn execute_command_at_revision(
        &self,
        command: ProjectCommand,
        label: impl Into<String>,
        expected_revision: ProjectRevision,
    ) -> Result<ProjectCommandResult, DesktopProjectCommandError> {
        self.execute_bound_command(command, label, None, Some(expected_revision))
    }

    pub(super) fn execute_bound_command(
        &self,
        command: ProjectCommand,
        label: impl Into<String>,
        merge_key: Option<String>,
        expected_revision: Option<ProjectRevision>,
    ) -> Result<ProjectCommandResult, DesktopProjectCommandError> {
        if self.access_mode == ProjectAccessMode::ReadOnly {
            return Err(DesktopProjectCommandError::ReadOnly);
        }
        if let Some(message) = self._lease.as_ref().and_then(|lease| match lease.lock() {
            Ok(held) => held.health_error(),
            Err(_) => Some("writer lease poisoned".into()),
        }) {
            return Err(DesktopProjectCommandError::LeaseUnhealthy(message));
        }
        let command_id = self
            .command_ids
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?
            .generate::<ProjectCommandId>();
        let mut resource = self
            .resource
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?;
        let external = self
            .external
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?;
        let external_state = external.poll(resource.has_uncommitted_changes())?;
        let settings_only = matches!(command, ProjectCommand::RefreshProjectSettings { .. })
            && match &external_state {
                ProjectExternalChangeState::ReloadAvailable { paths }
                | ProjectExternalChangeState::Conflict { paths } => {
                    paths.iter().all(|p| p == "project.json")
                }
                ProjectExternalChangeState::Unchanged => true,
            };
        if external_state != ProjectExternalChangeState::Unchanged && !settings_only {
            return Err(DesktopProjectCommandError::ExternalChangesPending(
                external_state,
            ));
        }
        drop(external);
        let request = ProjectCommandRequest {
            command_id,
            expected_revision: expected_revision.unwrap_or_else(|| resource.revision()),
            principal: self.principal.clone(),
            label: label.into(),
            merge_key,
            dry_run: false,
            command,
        };
        let result = pollster::block_on(resource.execute(&request));
        if result.status == crate::ProjectCommandStatus::Applied {
            self.external
                .lock()
                .map_err(|_| DesktopProjectCommandError::Poisoned)?
                .acknowledge(
                    resource
                        .last_publication()
                        .expect("applied command published images"),
                );
        }
        Ok(result)
    }

    pub fn register_domain_adapter(
        &self,
        adapter: std::sync::Arc<dyn crate::ProjectDomainAdapter>,
    ) -> Result<(), DesktopProjectCommandError> {
        self.resource
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?
            .register_domain_adapter(adapter)
            .map_err(DesktopProjectCommandError::Command)
    }

    pub fn registered_domain_adapter_count(&self) -> usize {
        self.resource
            .lock()
            .expect("project resource session poisoned")
            .domain_adapter_count()
    }

    pub fn poll_external_changes(
        &self,
    ) -> Result<ProjectExternalChangeState, DesktopProjectCommandError> {
        let dirty = self
            .resource
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?
            .has_uncommitted_changes();
        Ok(self
            .external
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?
            .poll(dirty)?)
    }

    pub fn prepare_external_changes(
        &self,
    ) -> Result<crate::ExternalChangePlan, DesktopProjectCommandError> {
        let pending = self.poll_external_changes()?;
        let paths = match pending {
            ProjectExternalChangeState::Unchanged => Vec::new(),
            ProjectExternalChangeState::ReloadAvailable { paths }
            | ProjectExternalChangeState::Conflict { paths } => paths,
        };
        let resource = self
            .resource
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?;
        pollster::block_on(resource.prepare_external_changes(self.principal.clone(), &paths))
            .map_err(DesktopProjectCommandError::Command)
    }

    pub fn apply_external_changes(
        &self,
        plan: crate::ExternalChangePlan,
        resolutions: &std::collections::BTreeMap<String, crate::ExternalChangeResolution>,
    ) -> Result<ProjectCommandResult, DesktopProjectCommandError> {
        if self.access_mode == ProjectAccessMode::ReadOnly {
            return Err(DesktopProjectCommandError::ReadOnly);
        }
        if let Some(message) = self._lease.as_ref().and_then(|lease| match lease.lock() {
            Ok(held) => held.health_error(),
            Err(_) => Some("writer lease poisoned".into()),
        }) {
            return Err(DesktopProjectCommandError::LeaseUnhealthy(message));
        }
        let mut resource = self
            .resource
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?;
        let result = pollster::block_on(resource.apply_external_changes(plan, resolutions));
        if result.status == crate::ProjectCommandStatus::Applied {
            self.external
                .lock()
                .map_err(|_| DesktopProjectCommandError::Poisoned)?
                .acknowledge(
                    resource
                        .last_publication()
                        .expect("external resolution published"),
                );
        }
        Ok(result)
    }

    pub fn reload_external_changes(&self) -> Result<(), DesktopProjectCommandError> {
        let pending = self.poll_external_changes()?;
        let paths = match &pending {
            ProjectExternalChangeState::Unchanged => &[][..],
            ProjectExternalChangeState::ReloadAvailable { paths }
            | ProjectExternalChangeState::Conflict { paths } => paths.as_slice(),
        };
        if paths == ["project.json"] {
            let query = crate::ProjectSettingsQuery {
                project: self.manifest.project_id,
                expected_revision: self.revision(),
            };
            let view =
                pollster::block_on(ProjectSessionQueryPort::query_project_settings(self, query))
                    .map_err(|e| {
                        DesktopProjectCommandError::Command(crate::ProjectCommandError::new(
                            crate::ProjectErrorCode::InvalidRequest,
                            e.to_string(),
                        ))
                    })?;
            let result = self.execute_command_at_revision(
                ProjectCommand::RefreshProjectSettings {
                    expected_manifest: view.manifest_hash,
                },
                "载入文件项目设置",
                view.revision,
            )?;
            if result.status != crate::ProjectCommandStatus::Applied {
                let diagnostic = result.diagnostics.first().ok_or_else(|| {
                    DesktopProjectCommandError::ExternalChangesPending(pending.clone())
                })?;
                return Err(DesktopProjectCommandError::Command(
                    crate::ProjectCommandError::new(diagnostic.code, diagnostic.message.clone()),
                ));
            }
            return Ok(());
        }
        if paths.iter().any(|path| path.starts_with("Content/")) {
            let plan = self.prepare_external_changes()?;
            // Reload receives valid clean updates only. Creation, deletion, and dirty conflict
            // require a reviewed plan and explicit per-path resolutions.
            if plan.entries().iter().any(|entry| {
                entry.dirty
                    || entry.diagnostic.is_some()
                    || entry.kind != crate::ExternalChangeKind::Updated
            }) {
                return Err(DesktopProjectCommandError::ExternalChangesPending(pending));
            }
            let resolutions = plan
                .entries()
                .iter()
                .map(|entry| {
                    (
                        entry.path.clone(),
                        crate::ExternalChangeResolution::AcceptExternal,
                    )
                })
                .collect();
            let result = self.apply_external_changes(plan, &resolutions)?;
            if result.status != crate::ProjectCommandStatus::Applied {
                let diagnostic = &result.diagnostics[0];
                return Err(DesktopProjectCommandError::Command(
                    crate::ProjectCommandError::new(diagnostic.code, &diagnostic.message),
                ));
            }
            return Ok(());
        }
        if paths
            .iter()
            .any(|path| path != crate::publication::PROJECT_HEAD_PATH)
        {
            return Err(DesktopProjectCommandError::ExternalChangesPending(pending));
        }
        let mut resource = self
            .resource
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?;
        pollster::block_on(resource.reload_from_storage())?;
        let mut external = self
            .external
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?;
        external.acknowledge(resource.last_publication().expect("reloaded publication"));
        let remaining = external.poll(resource.has_uncommitted_changes())?;
        if remaining != ProjectExternalChangeState::Unchanged {
            return Err(DesktopProjectCommandError::ExternalChangesPending(
                remaining,
            ));
        }
        Ok(())
    }
}

