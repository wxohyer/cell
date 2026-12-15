//! 蓝图会话投影、游标推进、内容/几何回执与失效回收逻辑。

use super::*;

impl ProjectController {
    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn invalidate_session_blueprint_content_semantics(
        &mut self,
        accepted: &cell_project::ProjectSessionEditResult,
    ) {
        let Some(snapshot) = self.blueprint_author.snapshot.as_ref() else {
            return;
        };
        if snapshot
            .edit_cursor
            .is_none_or(|cursor| cursor.session != accepted.to.session)
        {
            return;
        }
        let content = accepted.changes.iter().any(|change| {
            let cell_project::ProjectChange::Semantic { asset, diff, .. } = change else {
                return false;
            };
            *asset == snapshot.asset
                && diff.changes.iter().any(|change| match change {
                    SemanticChange::PropertyChanged {
                        target, property, ..
                    } => {
                        blueprint_editor::parse_node_target(target).is_some_and(|(owner, _, _)| {
                            owner == snapshot.asset.into_raw()
                                && matches!(
                                    property.as_str(),
                                    "behavior.node_title"
                                        | "behavior.node_enabled"
                                        | "behavior.node_property"
                                        | "blueprint.title"
                                        | "blueprint.enabled"
                                        | "blueprint.value"
                                )
                        })
                    }
                    SemanticChange::NodeEnabledChanged {
                        target,
                        before,
                        after,
                    } => {
                        before != after
                            && (blueprint_editor::parse_node_target(target)
                                .is_some_and(|(owner, _, _)| owner == snapshot.asset.into_raw())
                                || blueprint_editor::parse_pin_target(target).is_some_and(
                                    |(owner, _, _, _)| owner == snapshot.asset.into_raw(),
                                ))
                    }
                    SemanticChange::NodeUpdated { before, after } => {
                        blueprint_editor::parse_node_target(&before.reference)
                            .is_some_and(|(owner, _, _)| owner == snapshot.asset.into_raw())
                            && (before.label != after.label
                                || before.state.enabled != after.state.enabled
                                || ["blueprint.title", "blueprint.enabled", "blueprint.value"]
                                    .iter()
                                    .any(|key| {
                                        let key = SemanticName::new(*key).expect("static property");
                                        before.properties.get(&key) != after.properties.get(&key)
                                    }))
                    }
                    _ => false,
                })
        });
        if content {
            self.blueprint_author.declaration_semantics_current = false;
            self.blueprint_author.declaration_semantics_invalidated =
                Some((snapshot.project, snapshot.asset, accepted.to.session));
        }
    }
    pub(crate) fn blueprint_declaration_semantics_current(&self) -> bool {
        #[cfg(feature = "memory-authoring-test")]
        {
            self.blueprint_snapshot().is_some()
                && self.blueprint_author.declaration_semantics_current
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        {
            self.blueprint_snapshot().is_some()
        }
    }
    pub(crate) fn request_blueprint_declaration_read(&mut self) {
        #[cfg(feature = "memory-authoring-test")]
        {
            self.blueprint_author.full_declaration_read = true;
            self.blueprint_author.slice_declaration_semantics = None;
        }
        self.clear_blueprint_snapshot_qualification();
        self.blueprint_author.attempted = None;
        self.blueprint_author.error = Some("正在从当前作品读取声明与函数正文…".into());
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(crate) fn blueprint_content_receipt(
        &self,
    ) -> Option<&blueprint_editor_frontend::content_receipt::BlueprintContentReceipt> {
        self.blueprint_author
            .content_receipt
            .as_ref()
            .filter(|receipt| {
                self.blueprint_edit_context() == Some(receipt.after)
                    && self
                        .blueprint_author
                        .root_lease
                        .as_ref()
                        .is_some_and(|lease| {
                            self.blueprint_author
                                .snapshot
                                .as_ref()
                                .is_some_and(|snapshot| {
                                    snapshot.edit_cursor == Some(lease.cursor())
                                        && lease.cursor() == receipt.to
                                        && lease.root_identity() == receipt.root
                                })
                        })
            })
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(crate) fn blueprint_projection_root_source(
        &self,
    ) -> Option<(
        cell_project::ProjectEditCursor,
        cell_project::ProjectDocumentRootId,
    )> {
        let snapshot = self.blueprint_snapshot()?;
        let lease = self.blueprint_author.root_lease.as_ref()?;
        (snapshot.project == lease.project()
            && snapshot.asset == lease.asset()
            && snapshot.project_revision == lease.published_revision()
            && snapshot.edit_cursor == Some(lease.cursor())
            && snapshot.document_revision == lease.author_revision())
        .then(|| (lease.cursor(), lease.root_identity()))
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn try_apply_session_blueprint_content(
        &mut self,
        session: &dyn ProjectSessionPort,
        accepted: &cell_project::ProjectSessionEditResult,
    ) -> Result<bool, ProjectSessionPortError> {
        let Some(baseline) = self.blueprint_author.snapshot.as_deref() else {
            return Ok(false);
        };
        let Some((receipt, lease)) =
            project_session_blueprint_content(session, baseline, accepted)?
        else {
            return Ok(false);
        };
        close_blueprint_projection_cursor(session, accepted.to)?;
        let Some(snapshot) = self
            .blueprint_author
            .snapshot
            .as_mut()
            .and_then(Arc::get_mut)
        else {
            return Ok(false);
        };
        if Arc::strong_count(&snapshot.document) != 1 {
            return Ok(false);
        }
        let graph = Arc::make_mut(&mut snapshot.document);
        for patch in &receipt.nodes {
            patch.apply(graph.node_mut(patch.id).expect("prepared node"));
        }
        snapshot.document_revision = lease.author_revision();
        snapshot.project_revision = lease.published_revision();
        snapshot.edit_cursor = Some(lease.cursor());
        snapshot.dirty = lease.dirty();
        self.blueprint_author.geometry_receipt = None;
        self.blueprint_author.content_receipt = Some(receipt.clone());
        self.blueprint_author.declaration_semantics_current = false;
        self.blueprint_author.root_lease = Some(lease.clone());
        self.blueprint_author.error = None;
        self.blueprint_author.read_lease =
            Some((self.session_binding_generation, Some(lease.cursor())));
        self.blueprint_author.attempted = self.blueprint_key();
        if lease.domain() == "cell.ui" {
            self.project_session_ui_embedded_content(accepted, lease, &receipt);
        }
        Ok(true)
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(crate) fn blueprint_geometry_receipt(
        &self,
    ) -> Option<&blueprint_editor_frontend::geometry_receipt::BlueprintGeometryReceipt> {
        self.blueprint_author
            .geometry_receipt
            .as_ref()
            .filter(|receipt| {
                self.blueprint_edit_context() == Some(receipt.after)
                    && receipt.before.same_graph(receipt.after)
                    && receipt.from.seq < receipt.to.seq
                    && self
                        .blueprint_author
                        .root_lease
                        .as_ref()
                        .is_some_and(|lease| {
                            lease.project() == receipt.after.project
                                && lease.asset() == receipt.after.asset
                                && lease.published_revision() == receipt.after.project_revision
                                && self
                                    .blueprint_author
                                    .snapshot
                                    .as_ref()
                                    .is_some_and(|snapshot| {
                                        snapshot.edit_cursor == Some(lease.cursor())
                                            && lease.cursor() == receipt.to
                                            && lease.root_identity() == receipt.root
                                            && receipt.from.session == receipt.to.session
                                            && receipt.nodes.iter().all(|patch| {
                                                snapshot.document.node(patch.id).is_some_and(
                                                    |node| {
                                                        node.position == patch.after_position
                                                            && node.size == patch.after_size
                                                    },
                                                ) && snapshot
                                                    .document
                                                    .presentation
                                                    .nodes
                                                    .get(&patch.id)
                                                    == patch.after_presentation.as_ref()
                                            })
                                            && receipt.groups.iter().all(|patch| {
                                                snapshot.document.presentation.groups.get(&patch.id)
                                                    == Some(&patch.after)
                                            })
                                    })
                                && lease.author_revision() == receipt.after.document_revision
                        })
            })
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn try_apply_session_blueprint_geometry(
        &mut self,
        session: &dyn ProjectSessionPort,
        accepted: &cell_project::ProjectSessionEditResult,
    ) -> Result<bool, ProjectSessionPortError> {
        let Some(baseline) = self.blueprint_author.snapshot.as_deref() else {
            return Ok(false);
        };
        let prepared = project_session_blueprint_fields(session, baseline, accepted)?;
        let Some((receipt, lease)) = prepared else {
            return Ok(false);
        };
        // Acceptance continuity survives a refused hot presentation patch. The
        // getter publishes it only after the exact after root/cursor and local
        // after image have actually reached the qualified snapshot.
        self.blueprint_author.geometry_receipt = Some(receipt.clone());
        close_blueprint_projection_cursor(session, accepted.to)?;
        let Some(snapshot) = self
            .blueprint_author
            .snapshot
            .as_mut()
            .and_then(Arc::get_mut)
        else {
            return Ok(false);
        };
        let changed = !receipt.nodes.is_empty() || !receipt.groups.is_empty();
        if changed {
            // Weak source memos do not own this graph. With one strong owner,
            // make_mut only detaches weak pointers and moves the existing graph;
            // it cannot invoke BlueprintEditor::clone.
            if Arc::strong_count(&snapshot.document) != 1 {
                return Ok(false);
            }
            let editor = Arc::make_mut(&mut snapshot.document);
            apply_geometry_patches(editor, &receipt.nodes, &receipt.groups);
        }
        snapshot.document_revision = lease.author_revision();
        snapshot.project_revision = lease.published_revision();
        snapshot.edit_cursor = Some(lease.cursor());
        snapshot.dirty = lease.dirty();
        self.blueprint_author.geometry_receipt = Some(receipt.clone());
        self.blueprint_author.root_lease = Some(lease.clone());
        self.blueprint_author.error = None;
        self.blueprint_author.read_lease =
            Some((self.session_binding_generation, Some(lease.cursor())));
        self.blueprint_author.attempted = self.blueprint_key();
        self.blueprint_author.applied_receipt =
            Some(crate::blueprint_actions::BlueprintAppliedReceipt {
                before: receipt.before,
                after: receipt.after,
            });
        if changed && lease.domain() == "cell.ui" {
            self.rebind_session_ui_geometry(accepted, lease);
        }
        Ok(true)
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn rebind_session_blueprint_ui_fields(
        &mut self,
        accepted: &cell_project::ProjectSessionEditResult,
        lease: cell_project::ProjectAuthorRootLease,
    ) {
        let Some(snapshot) = self
            .blueprint_author
            .snapshot
            .as_mut()
            .or(self.blueprint_author.declaration_projection.as_mut())
        else {
            return;
        };
        if snapshot.project != lease.project()
            || snapshot.asset != lease.asset()
            || snapshot.edit_cursor != Some(accepted.from)
        {
            return;
        }
        // A verified UI-only field effect preserves the embedded Blueprint
        // component, while its owning root/revision and edit cursor still change.
        let snapshot = Arc::make_mut(snapshot);
        let before = BlueprintEditContext {
            project: snapshot.project,
            asset: snapshot.asset,
            graph: snapshot.graph,
            project_revision: snapshot.project_revision,
            document_revision: snapshot.document_revision,
        };
        snapshot.document_revision = lease.author_revision();
        snapshot.project_revision = lease.published_revision();
        snapshot.edit_cursor = Some(lease.cursor());
        snapshot.dirty = lease.dirty();
        self.blueprint_author.geometry_receipt = Some(
            blueprint_editor_frontend::geometry_receipt::BlueprintGeometryReceipt {
                before,
                after: BlueprintEditContext {
                    project: snapshot.project,
                    asset: snapshot.asset,
                    graph: snapshot.graph,
                    project_revision: snapshot.project_revision,
                    document_revision: snapshot.document_revision,
                },
                nodes: Vec::new(),
                groups: Vec::new(),
                before_source: Arc::downgrade(&snapshot.document),
                from: accepted.from,
                to: accepted.to,
                root: lease.root_identity(),
            },
        );
        self.blueprint_author.read_lease =
            Some((self.session_binding_generation, Some(lease.cursor())));
        self.blueprint_author.root_lease = Some(lease);
        self.blueprint_author.error = None;
        self.blueprint_author.attempted = self.blueprint_key();
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn session_blueprint_projection(
        &self,
    ) -> Option<Arc<BlueprintAuthorSnapshot>> {
        self.blueprint_author.snapshot.clone().filter(|snapshot| {
            Some(snapshot.project) == self.current_project_id() && snapshot.edit_cursor.is_some()
        })
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn retire_session_blueprint_for_changes(
        &mut self,
        changes: &[cell_project::ProjectChange],
    ) {
        if self
            .blueprint_author
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| {
                super::production_authoring::author_body_changed(changes, snapshot.asset)
            })
        {
            self.retire_blueprint_projection();
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn advance_session_blueprint_cursor(
        &mut self,
        accepted: &cell_project::ProjectSessionEditResult,
    ) {
        let Some(snapshot) = self.blueprint_author.snapshot.as_mut() else {
            return;
        };
        if snapshot.edit_cursor != Some(accepted.from)
            || super::production_authoring::author_body_changed(&accepted.changes, snapshot.asset)
        {
            return;
        }
        let snapshot = Arc::make_mut(snapshot);
        snapshot.edit_cursor = Some(accepted.to);
        if self.blueprint_author.read_lease
            == Some((self.session_binding_generation, Some(accepted.from)))
        {
            self.blueprint_author.read_lease =
                Some((self.session_binding_generation, Some(accepted.to)));
        }
        for change in &accepted.changes {
            if let cell_project::ProjectChange::WorkingCopyChanged { asset, dirty } = change
                && *asset == snapshot.asset
            {
                snapshot.dirty = *dirty;
            }
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn install_session_blueprint_receipt(
        &mut self,
        accepted: &cell_project::ProjectSessionEditResult,
        delivery: Option<Result<Arc<BlueprintAuthorSnapshot>, ProjectSessionPortError>>,
    ) {
        let Some(previous) = self.blueprint_author.snapshot.as_ref() else {
            return;
        };
        if !super::production_authoring::author_body_changed(&accepted.changes, previous.asset) {
            return;
        }
        match delivery {
            Some(Ok(mut next))
                if next.project == previous.project
                    && next.asset == previous.asset
                    && next.graph == previous.graph
                    && next.edit_cursor == Some(accepted.to) =>
            {
                let revision = self.document_revision.unwrap_or(next.project_revision);
                if !self.publication_bridge(next.project_revision, revision, accepted.to.session) {
                    self.retire_blueprint_projection();
                    return;
                }
                Arc::make_mut(&mut next).project_revision = revision;
                self.blueprint_author.snapshot = Some(next);
                self.blueprint_author.error = None;
                self.blueprint_author.attempted = self.blueprint_key();
            }
            _ => self.retire_blueprint_projection(),
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn rebase_session_blueprint_revision(
        &mut self,
        from: ProjectRevision,
        to: ProjectRevision,
    ) {
        if let Some(snapshot) = self.blueprint_author.snapshot.as_mut()
            && snapshot.project_revision == from
        {
            Arc::make_mut(snapshot).project_revision = to;
        }
        if let Some(key) = self.blueprint_author.attempted.as_mut()
            && key.2 == from.value()
        {
            key.2 = to.value();
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn rebase_session_blueprint_publication(
        &mut self,
        saved: &cell_project::ProjectSessionSaveResult,
    ) {
        let Some(snapshot) = self.blueprint_author.snapshot.clone() else {
            return;
        };
        if snapshot.project_revision != saved.command.diff.from_revision
            && snapshot.project_revision != saved.command.revision
        {
            return;
        }
        let old_key = (
            snapshot.project,
            snapshot.asset,
            snapshot.project_revision.value(),
            Some(snapshot.graph),
        );
        // A retained but invisible graph is not a current publication delivery.
        if self.blueprint_key() != Some(old_key) {
            return;
        }
        if self.blueprint_author.pending_edit {
            // The original command/result still owns its lease and must be consumed.
            return;
        }
        if self.blueprint_author.error.is_some() || self.blueprint_author.read_retry_requested {
            self.invalidate_blueprint_publication_read();
            return;
        }
        let verified = (|| {
            let session = self.session.as_ref()?;
            let cursor = snapshot.edit_cursor?;
            let (asset, kind) = self.active_document()?;
            let expected_kind = match kind {
                EditorKind::Blueprint => db::AssetKind::Blueprint,
                EditorKind::Ui => db::AssetKind::Custom("ui".into()),
                EditorKind::Scene => db::AssetKind::Scene,
                EditorKind::Prefab => db::AssetKind::Prefab,
                EditorKind::Effect => db::AssetKind::Custom("cell.effect".into()),
                _ => return None,
            };
            if asset != snapshot.asset
                || self.active_editor != kind
                || !self.blueprint_author.session_edits
                || !self
                    .production_authoring_mode()
                    .is_ok_and(|mode| mode == ProjectAuthoringMode::Session)
                || !self
                    .scene
                    .authoring_binding
                    .as_ref()
                    .is_some_and(|binding| ProjectSessionHandle::ptr_eq(binding, session))
                || self.blueprint_author.read_lease
                    != Some((self.session_binding_generation, Some(cursor)))
                || self.blueprint_author.attempted != Some(old_key)
                || session.manifest().project_id != snapshot.project
                || session.author_cursor().ok()? != Some(cursor)
                || cursor.session != saved.saved_through.session
                || cursor.seq < saved.saved_through.seq
            {
                return None;
            }
            let current = session.current_explorer_snapshot().ok()?;
            let catalog = session.current_catalog().ok()?;
            if current.project_id != snapshot.project
                || current.generation != saved.command.revision.value()
                || catalog.project_id != snapshot.project
                || catalog
                    .assets
                    .get(&asset)
                    .is_none_or(|record| record.id != asset || record.kind != expected_kind)
            {
                return None;
            }
            let actual = self.current_session_author_metadata(asset, saved.command.revision)?;
            (actual.cursor == cursor
                && actual.document_revision == snapshot.document_revision
                && session.author_cursor().ok()? == Some(cursor))
            .then_some(actual)
        })();
        let Some(actual) = verified else {
            self.invalidate_blueprint_publication_read();
            return;
        };
        let next = Arc::make_mut(
            self.blueprint_author
                .snapshot
                .as_mut()
                .expect("verified projection"),
        );
        next.project_revision = saved.command.revision;
        next.dirty = actual.dirty;
        next.edit_cursor = Some(actual.cursor);
        self.blueprint_author.attempted = Some((
            next.project,
            next.asset,
            saved.command.revision.value(),
            Some(next.graph),
        ));
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn invalidate_blueprint_publication_read(&mut self) {
        // Use the formal view invalidation entry, not a replay of an author command.
        self.invalidate_blueprint_work();
        self.blueprint_author.read_lease = None;
        self.blueprint_author.read_retries = 0;
        self.blueprint_author.read_retry_requested = false;
        // The caller installs the new Published revision after this hook. The normal
        // poll/start entry then dispatches its first read with a fresh bounded budget.
    }
    pub(in crate::project_controller) fn retire_blueprint_projection(&mut self) {
        self.clear_blueprint_snapshot_qualification();
        self.blueprint_author.attempted = None;
        self.blueprint_author.snapshot = None;
        #[cfg(feature = "memory-authoring-test")]
        {
            self.blueprint_author.declaration_projection = None;
            self.blueprint_author.root_lease = None;
            self.blueprint_author.geometry_receipt = None;
            self.blueprint_author.pending_local_projection = None;
            self.blueprint_author.accepted_presentation = None;
        }
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn retire_session_blueprint_projection(&mut self) {
        self.retire_blueprint_view(None);
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn retire_blueprint_view(
        &mut self,
        changes: Option<&cell_project::ProjectDiff>,
    ) {
        self.retire_blueprint_projection();
        self.blueprint_author
            .generation
            .fetch_add(1, Ordering::AcqRel);
        // A verified author-only edit may retire its own graph. Other tabs
        // keep routing identities only. On return they need fresh read leases.
        let edits = changes.and_then(|diff| diff.author_edits_without_catalog_changes());
        let project = self.current_project_id();
        let unaffected = |&(owner, asset): &(ProjectId, AssetId)| {
            Some(owner) == project
                && edits
                    .as_ref()
                    .is_some_and(|changed| !changed.contains_key(&asset))
        };
        self.blueprint_author
            .graph_targets
            .retain(|key, _| unaffected(key));
        self.blueprint_author
            .owner_graph_requested
            .retain(unaffected);
        self.blueprint_author.initialize_owner_graph = None;
        self.blueprint_author.selected = None;
        self.blueprint_author.selected_nodes.clear();
        self.blueprint_author.read_lease = None;
        self.blueprint_author.read_retries = 0;
        self.blueprint_author.read_retry_requested = false;
        self.blueprint_author.error = None;
        // pending_edit/spatial_pending/applied_receipt and submitted selection
        // retain their original completion ownership across the view invalidation.
    }
    /// A second click may recover an exhausted discovery but must not restart
    /// an in-flight read, a submitted write or a qualified, editable graph.
    pub(crate) fn retry_effect_blueprint_open(&mut self) -> bool {
        let Some((asset, EditorKind::Effect)) = self.active_document() else {
            return false;
        };
        if self.blueprint_edit_context().is_some()
            || self.blueprint_author_admission_pending()
            || self.session_save_pending()
        {
            return false;
        }
        // A removed/restored attachment may have a different definition ID.
        // A failed selection cannot be reused as the canonical discovery key.
        if let Some(project) = self.current_project_id() {
            self.blueprint_author
                .graph_targets
                .remove(&(project, asset));
        }
        self.open_owned_blueprint_graph();
        true
    }

    /// Retire only an unsent initialization intent. Never cancel a submitted
    /// author command or create a new one from a passive view refresh.
    pub(crate) fn cancel_effect_blueprint_discovery(&mut self) {
        if let Some((project, (asset, EditorKind::Effect))) =
            self.current_project_id().zip(self.active_document())
            && self.blueprint_author.initialize_owner_graph == Some((project, asset))
        {
            self.blueprint_author.initialize_owner_graph = None;
        }
    }

    /// An explicit Logic transition may initialize an owner once, after discovery.
    /// Passive projection refreshes do not grant that intent.
    pub fn open_owned_blueprint_graph(&mut self) {
        self.request_owned_blueprint_graph();
        let Some((
            project,
            (asset, EditorKind::Ui | EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect),
        )) = self.current_project_id().zip(self.active_document())
        else {
            return;
        };
        if self.blueprint_snapshot().is_none() || self.blueprint_author.error.is_some() {
            self.blueprint_author.initialize_owner_graph = Some((project, asset));
            self.blueprint_author.attempted = None;
        }
    }

    /// View-only request to discover the canonical graph from the complete owner body.
    /// Prefab reads its definition asset, never a projected Scene instance.
    pub fn request_owned_blueprint_graph(&mut self) {
        if let Some((
            project,
            (asset, EditorKind::Ui | EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect),
        )) = self.current_project_id().zip(self.active_document())
        {
            self.blueprint_author
                .owner_graph_requested
                .insert((project, asset));
        }
    }
}
