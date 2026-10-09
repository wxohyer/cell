//! Bounded, staged reads. A busy asset page never replays a successful settings read.
use super::*;
impl CellEditor {
    pub(super) fn dispatch_project_settings_read(
        &mut self,
        lease: Lease,
        session: cell_project::ProjectSessionHandle,
    ) -> Result<(), String> {
        let phase = self
            .project_settings
            .read_progress
            .as_ref()
            .ok_or("设置读取已取消")?
            .phase
            .clone();
        self.project_settings
            .tasks
            .dispatch(move || async move {
                let result = match phase {
                    ReadPhase::Revision => session.author_cursor().and_then(|before| {
                        session.current_explorer_snapshot().and_then(|snapshot| {
                            if snapshot.project_id != lease.project {
                                Err(cell_project::ProjectSessionPortError::new(
                                    cell_project::ProjectSessionErrorCode::RevisionConflict,
                                    "read settings",
                                    "项目已改变",
                                ))
                            } else {
                                let after = session.author_cursor()?;
                                if before != after {
                                    return Err(cell_project::ProjectSessionPortError::new(
                                        cell_project::ProjectSessionErrorCode::RevisionConflict,
                                        "read settings",
                                        "作者游标在读取时改变",
                                    ));
                                }
                                Ok(ReadReply::Revision(
                                    ProjectRevision::new(snapshot.generation),
                                    after,
                                ))
                            }
                        })
                    }),
                    ReadPhase::Settings | ReadPhase::VerifySettings => session
                        .query_project_settings(ProjectSettingsQuery {
                            project: lease.project,
                            expected_revision: lease.revision,
                        })
                        .await
                        .and_then(|settings| {
                            if session.author_cursor()? != lease.edit {
                                return Err(cell_project::ProjectSessionPortError::new(
                                    cell_project::ProjectSessionErrorCode::RevisionConflict,
                                    "read settings",
                                    "原作者游标已改变，请刷新",
                                ));
                            }
                            Ok(ReadReply::Settings(settings))
                        }),
                    ReadPhase::Entry | ReadPhase::VerifyEntry => session
                        .query_entrypoint(ProjectEntrypointQuery {
                            project: lease.project,
                            expected_revision: lease.revision,
                            role: "main".into(),
                        })
                        .await
                        .map(ReadReply::Entry),
                    ReadPhase::Assets(query) => {
                        session.query_assets(query).await.map(ReadReply::Assets)
                    }
                }
                .map_err(ReadError::port);
                (lease, result)
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    pub(super) fn accept_project_settings_read(
        &mut self,
        lease: &mut Lease,
        reply: ReadReply,
    ) -> Result<Option<Snapshot>, ReadError> {
        let source = self
            .project_settings
            .read_session
            .clone()
            .ok_or("设置来源已失效")?;
        let progress = self
            .project_settings
            .read_progress
            .as_mut()
            .ok_or("设置读取已取消")?;
        match (&progress.phase, reply) {
            (ReadPhase::Revision, ReadReply::Revision(revision, edit)) => {
                lease.revision = revision;
                lease.edit = edit;
                progress.phase = ReadPhase::Settings;
            }
            (ReadPhase::Settings, ReadReply::Settings(settings)) => {
                if settings.project != lease.project || settings.revision != lease.revision {
                    return Err("项目设置版本已改变".into());
                }
                if settings.external_settings.is_some() {
                    return Ok(Some(Snapshot {
                        lease: *lease,
                        source: source.clone(),
                        settings,
                        assets: Vec::new(),
                    }));
                }
                progress.settings = Some(settings);
                progress.phase = ReadPhase::Entry;
            }
            (ReadPhase::Entry, ReadReply::Entry(entry)) => {
                if entry.project != lease.project
                    || entry.project_revision != lease.revision
                    || entry.role != "main"
                {
                    return Err("主入口查询身份已改变".into());
                }
                let policy = entry.policy.as_ref().ok_or("项目尚未声明主入口类型")?;
                let mut query = ProjectAssetQuery::new(lease.project);
                query.expected_revision = Some(lease.revision);
                query.limit = 256;
                query.kinds = policy
                    .allowed_kinds
                    .iter()
                    .filter(|kind| {
                        matches!(kind, db::AssetKind::Blueprint | db::AssetKind::Scene)
                            || matches!(kind,db::AssetKind::Custom(name) if name=="ui")
                    })
                    .cloned()
                    .collect();
                if query.kinds.is_empty() {
                    return Err("此项目没有可用的主入口类型".into());
                }
                if entry.entry.as_ref().map(|entry| entry.asset)
                    != progress.settings.as_ref().and_then(|s| s.settings.main)
                {
                    return Err("项目设置与入口读取版本不一致".into());
                }
                progress.entry = Some(entry);
                progress.phase = ReadPhase::Assets(query);
            }
            (ReadPhase::Assets(query), ReadReply::Assets(page)) => {
                if page.schema_version != cell_project::ASSET_QUERY_SCHEMA_VERSION
                    || page.project != lease.project
                    || page.project_revision != lease.revision
                {
                    return Err("项目查询版本已改变".into());
                }
                progress.pages += 1;
                if progress.pages > 64 || progress.assets.len() + page.assets.len() > MAX_CHOICES {
                    return Err("入口资源列表超出分页预算".into());
                }
                for asset in &page.assets {
                    if !query.kinds.contains(&asset.kind) || !progress.seen.insert(asset.asset) {
                        return Err("入口查询返回重复或错误类型的资源".into());
                    }
                    progress.bytes = progress
                        .bytes
                        .saturating_add(128)
                        .saturating_add(asset.display_name.len())
                        .saturating_add(asset.relative_path.as_str().len());
                }
                if progress.bytes > 4 * 1024 * 1024 {
                    return Err("入口资源列表超出显示预算".into());
                }
                progress.assets.extend(page.assets);
                progress.phase = match page.next_cursor {
                    Some(cursor) => {
                        if query.cursor.as_ref() == Some(&cursor) {
                            return Err("入口查询游标未前进".into());
                        }
                        let mut query = query.clone();
                        query.cursor = Some(cursor);
                        ReadPhase::Assets(query)
                    }
                    None => ReadPhase::VerifyEntry,
                };
            }
            (ReadPhase::VerifyEntry, ReadReply::Entry(entry)) => {
                if progress.entry.as_ref() != Some(&entry) {
                    return Err("入口或入口策略已改变，请刷新".into());
                }
                if entry.entry.as_ref().is_some_and(|entry| {
                    !progress
                        .assets
                        .iter()
                        .any(|asset| asset.asset == entry.asset)
                }) {
                    return Err("当前主入口不可用于此项目，请刷新权限后重试".into());
                }
                progress.phase = ReadPhase::VerifySettings;
            }
            (ReadPhase::VerifySettings, ReadReply::Settings(settings)) => {
                if progress.settings.as_ref() != Some(&settings) {
                    return Err("project.json 在读取期间已改变，请刷新".into());
                }
                return Ok(Some(Snapshot {
                    lease: *lease,
                    source,
                    settings,
                    assets: std::mem::take(&mut progress.assets),
                }));
            }
            _ => return Err("设置读取阶段已过期".into()),
        }
        Ok(None)
    }
    pub(in crate::ui) fn poll_project_settings(&mut self) -> bool {
        let mut changed = self.reconcile_project_settings_tab();
        changed |= self.poll_settings_write();
        if self.project_settings.opened
            && self
                .project_settings
                .retry_at
                .is_some_and(|due| web_time::Instant::now() >= due)
        {
            self.project_settings.retry_at = None;
            if let Some((lease, session)) = self
                .project_settings
                .pending
                .zip(self.project_settings.read_session.clone())
            {
                if let Err(error) = self.dispatch_project_settings_read(lease, session) {
                    self.fail_settings_read(error);
                }
            }
        }
        if let Some(completion) = self.project_settings.tasks.poll() {
            changed = true;
            if let Some(mut lease) = self.project_settings.pending.take().filter(|lease| {
                self.project_settings.opened
                    && self.settings_lease_current(*lease)
                    && self
                        .project_settings
                        .read_session
                        .as_ref()
                        .is_some_and(|source| {
                            self.project_controller
                                .project_settings_source()
                                .ok()
                                .is_some_and(|(current, _)| {
                                    cell_project::ProjectSessionHandle::ptr_eq(source, &current)
                                })
                        })
            }) {
                let result = completion
                    .map_err(|error| ReadError::from(error.to_string()))
                    .and_then(|(source, result)| {
                        if source != lease {
                            Err("项目设置读取已过期".into())
                        } else {
                            result
                        }
                    });
                if result.as_ref().is_err_and(|error| error.retryable)
                    && self.project_settings.retries < 8
                {
                    let delay = 10u64 << self.project_settings.retries.min(4);
                    self.project_settings.retries += 1;
                    self.project_settings.pending = Some(lease);
                    self.project_settings.retry_at =
                        Some(web_time::Instant::now() + std::time::Duration::from_millis(delay));
                } else {
                    match result
                        .and_then(|reply| self.accept_project_settings_read(&mut lease, reply))
                    {
                        Ok(None) => {
                            self.project_settings.pending = Some(lease);
                            self.project_settings.retry_at = Some(web_time::Instant::now());
                        }
                        Ok(Some(snapshot)) => {
                            self.project_settings.draft = Some(snapshot.settings.settings.clone());
                            self.project_settings.snapshot = Some(snapshot);
                            self.project_settings.pending = None;
                            self.project_settings.read_progress = None;
                            self.project_settings.read_session = None;
                            self.project_settings.stale = false;
                            self.project_settings.read_failed = false;
                            self.project_settings.status = "已读取 project.json".into();
                            self.populate_project_settings_fields();
                        }
                        Err(error) => self.fail_settings_read(error.message),
                    }
                }
            }
        }
        if self.project_settings.opened
            && self.project_settings.snapshot.is_none()
            && self.project_settings.pending.is_none()
            && !self.project_settings.tasks.is_pending()
            && !self.project_settings.read_failed
            && self.project_settings.writing.is_none()
        {
            if let Err(error) = self.begin_project_settings_read() {
                self.fail_settings_read(error);
            }
        }
        if let Some(asset) = self.project_settings.locate_pending.take() {
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.project_browser,
                |w| {
                    let browser = w.as_any_mut().downcast_mut::<ProjectBrowser>().unwrap();
                    if browser.selected_entry().is_some_and(|entry| {
                        entry.source_id == "project" && entry.entry_key == asset.to_string()
                    }) {
                        browser.reveal_selected_entry();
                    }
                },
            );
            changed = true;
        }
        if self.project_settings.opened {
            self.sync_project_settings_form();
        }
        changed
    }
    fn fail_settings_read(&mut self, message: String) {
        self.project_settings.pending = None;
        self.project_settings.read_session = None;
        self.project_settings.read_progress = None;
        self.project_settings.read_failed = true;
        self.project_settings.stale = self.project_settings.snapshot.is_some();
        self.project_settings.status = format!("{message}；请刷新重试");
    }
}
