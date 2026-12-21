//! 蓝图快照刷新调度、资格轮询与本地投影延迟队列管理。

use super::*;

impl ProjectController {
    pub(in crate::project_controller) fn blueprint_refresh_needed(&self) -> bool {
        self.authoring.blueprint_author.snapshot_qualification.is_some()
            || self.blueprint_key().is_some_and(|key| {
                self.authoring.blueprint_author.attempted != Some(key)
                    || self.authoring.blueprint_author.read_retry_requested
                    || self.blueprint_read_source_changed()
            })
    }

    pub(super) fn blueprint_read_source_changed(&self) -> bool {
        self.authoring.blueprint_author.error.is_some()
            && self
                .session
                .as_ref()
                .and_then(|session| session.author_cursor().ok())
                .is_some_and(|cursor| {
                    self.authoring.blueprint_author.read_lease.is_some_and(|(binding, previous)| {
                        binding != self.session_binding_generation
                            // An unavailable cursor is not evidence of a new
                            // epoch. In particular a failed worker capture must
                            // not turn every later Some observation into a fresh
                            // initial-plus-three read budget.
                            || previous.zip(cursor).is_some_and(|(previous, current)| previous != current)
                    })
                })
    }

    pub(super) fn defer_blueprint_read(
        &mut self,
        key: (ProjectId, AssetId, u64, Option<GraphTarget>),
        cursor: Option<cell_project::ProjectEditCursor>,
        error: ProjectSessionPortError,
    ) -> ProjectControllerOutcome {
        self.authoring.blueprint_author.read_lease = Some((self.session_binding_generation, cursor));
        self.authoring.blueprint_author.attempted = Some(key);
        self.authoring.blueprint_author.error = Some(error.to_string());
        let retryable = matches!(
            error.code(),
            ProjectSessionErrorCode::Busy
                | ProjectSessionErrorCode::RevisionConflict
                | ProjectSessionErrorCode::Cancelled
        );
        self.authoring.blueprint_author.read_retry_requested =
            retryable && self.authoring.blueprint_author.read_retries < 3;
        if !self.authoring.blueprint_author.read_retry_requested
            && self.authoring.blueprint_author.initialize_owner_graph == Some((key.0, key.1))
        {
            self.authoring.blueprint_author.initialize_owner_graph = None;
        }
        #[cfg(test)]
        eprintln!(
            "R7_BLUEPRINT_READ stage=defer_full_read code={:?} operation={} key={key:?} retries={} retry_requested={}",
            error.code(),
            error.operation(),
            self.authoring.blueprint_author.read_retries,
            self.authoring.blueprint_author.read_retry_requested,
        );
        // An owner without an inline canvas offers creation or Library navigation.
        // Explicit graph requests and provider/authorization errors still fail.
        if (super::author_graph::is_missing_owner_attachment(&error)
            || (error.code() == ProjectSessionErrorCode::Unsupported
                && error.operation() == "owner graph projection"
                && key.3.is_none()))
            && self.current_project_id() == Some(key.0)
            && matches!(
                self.active_document(),
                Some((
                    asset,
                    EditorKind::Ui | EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect
                )) if asset == key.1
            )
        {
            return outcome(error.to_string());
        }
        // A read failure is not a rejected author command. Keep the last body
        // and its submitted pose until a matching authoritative delivery arrives.
        scene_port_outcome(error)
    }
    pub(super) fn clear_blueprint_snapshot_qualification(&mut self) {
        if let Some(retained) = self.authoring.blueprint_author.snapshot_qualification.take()
            && self.authoring.blueprint_author.attempted == Some(retained.key)
            && self.authoring.blueprint_author.generation.load(Ordering::Acquire) == retained.view_generation
        {
            self.authoring.blueprint_author.read_retry_requested = false;
        }
    }

    pub(super) fn fail_blueprint_snapshot_qualification(
        &mut self,
        key: (ProjectId, AssetId, u64, Option<GraphTarget>),
        cursor: Option<cell_project::ProjectEditCursor>,
        error: ProjectSessionPortError,
    ) -> ProjectControllerOutcome {
        self.clear_blueprint_snapshot_qualification();
        self.authoring.blueprint_author.read_lease = Some((self.session_binding_generation, cursor));
        self.authoring.blueprint_author.attempted = Some(key);
        self.authoring.blueprint_author.read_retry_requested = false;
        self.authoring.blueprint_author.error = Some(error.to_string());
        scene_port_outcome(error)
    }

    pub(super) fn defer_blueprint_snapshot_qualification(
        &mut self,
        key: (ProjectId, AssetId, u64, Option<GraphTarget>),
        cursor: Option<cell_project::ProjectEditCursor>,
        session: ProjectSessionHandle,
        snapshot: Arc<BlueprintAuthorSnapshot>,
        attempts: u8,
        error: Option<ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        if attempts >= MAX_BLUEPRINT_READ_ATTEMPTS {
            #[cfg(test)]
            eprintln!(
                "R7_BLUEPRINT_READ stage=qualification_exhausted key={key:?} attempts={attempts}"
            );
            return self.fail_blueprint_snapshot_qualification(
                key,
                cursor,
                error.expect("only an actual Busy proof consumes the last attempt"),
            );
        }
        self.authoring.blueprint_author.snapshot_qualification = Some(BlueprintSnapshotQualification {
            key,
            snapshot,
            cursor,
            session,
            binding_generation: self.session_binding_generation,
            view_generation: self.authoring.blueprint_author.generation.load(Ordering::Acquire),
            attempts,
            due: web_time::Instant::now()
                + std::time::Duration::from_millis(10_u64 << attempts.min(3)),
        });
        self.authoring.blueprint_author.read_lease = Some((self.session_binding_generation, cursor));
        self.authoring.blueprint_author.attempted = Some(key);
        self.authoring.blueprint_author.read_retry_requested = true;
        self.authoring.blueprint_author.error = Some("Blueprint 快照等待原来源资格校验…".into());
        #[cfg(test)]
        eprintln!("R7_BLUEPRINT_READ stage=defer_qualification key={key:?} attempts={attempts}");
        outcome("Blueprint 快照等待原来源资格校验…")
    }

    pub(super) fn poll_blueprint_snapshot_qualification(&mut self) -> Option<ProjectControllerOutcome> {
        let retained = self.authoring.blueprint_author.snapshot_qualification.as_ref()?;
        if self.blueprint_key() != Some(retained.key)
            || retained.binding_generation != self.session_binding_generation
            || retained.view_generation != self.authoring.blueprint_author.generation.load(Ordering::Acquire)
            || self
                .session
                .as_ref()
                .is_none_or(|bound| !ProjectSessionHandle::ptr_eq(bound, &retained.session))
        {
            // Only retire the old candidate's own frontier. A newer key or
            // generation may already own a separate refresh demand.
            self.clear_blueprint_snapshot_qualification();
            return Some(outcome("已忽略退役来源的 Blueprint 资格校验候选"));
        }
        if self.tasks.is_pending()
            || self.session_save_pending()
            || self.background_read_in_flight()
            || web_time::Instant::now() < retained.due
        {
            return None;
        }
        let event = BlueprintTaskEvent::Loaded {
            key: retained.key,
            session: Some(retained.session.clone()),
            cursor: retained.cursor,
            result: Ok(retained.snapshot.clone()),
        };
        Some(self.apply_blueprint_event(event))
    }






    pub(in crate::project_controller) fn start_blueprint_refresh(&mut self) -> Option<ProjectControllerOutcome> {
        if self.authoring.blueprint_author.snapshot_qualification.is_some() {
            return self.poll_blueprint_snapshot_qualification();
        }
        if self.background_read_in_flight() {
            return None;
        }
        let key = self.blueprint_key()?;
        if self.tasks.is_pending() {
            return None;
        }
        let source_changed = self.blueprint_read_source_changed();
        if self.authoring.blueprint_author.attempted == Some(key)
            && !self.authoring.blueprint_author.read_retry_requested
            && !source_changed
        {
            return None;
        }
        if self.authoring.blueprint_author.attempted != Some(key) || source_changed {
            self.authoring.blueprint_author.read_retries = 0;
        }
        if self.authoring.blueprint_author.read_retry_requested && !source_changed {
            self.authoring.blueprint_author.read_retries += 1;
        }
        self.authoring.blueprint_author.read_retry_requested = false;
        let session = self.session.as_ref()?.clone();
        let select_initial = !self
            .authoring.blueprint_author
            .graph_targets
            .contains_key(&(key.0, key.1));
        self.authoring.blueprint_author.attempted = Some(key);
        self.authoring.blueprint_author.error = None;
        if !self
            .authoring.blueprint_author
            .snapshot
            .as_ref()
            .is_some_and(|s| s.project == key.0 && s.asset == key.1 && Some(s.graph) == key.3)
        {
            self.authoring.blueprint_author.selected = None;
            self.authoring.blueprint_author.selected_nodes.clear();
            self.authoring.blueprint_author.created_selection = None;
        }
        let result = self.dispatch_task(
            move || async move {
                let cursor = session.author_cursor();
                let result = match &cursor {
                    Ok(_) => read_blueprint_snapshot(session.as_ref(), key, select_initial).await,
                    Err(error) => Err(error.clone()),
                };
                ProjectTaskEvent::Blueprint(BlueprintTaskEvent::Loaded {
                    key,
                    session: Some(session),
                    cursor: cursor.ok().flatten(),
                    result,
                })
            },
            "正在读取 Blueprint…".into(),
        );
        if result.error_code.is_some() {
            self.authoring.blueprint_author.error = Some(result.status.clone());
        }
        Some(result)
    }
}
