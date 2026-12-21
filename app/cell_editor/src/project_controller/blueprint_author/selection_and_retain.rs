//! 蓝图目标图切换、节点选择、片段复制、快照保留与文档结果应用。

use super::*;

impl ProjectController {
    pub fn blueprint_graph_target(&self) -> Option<GraphTarget> {
        self.current_project_id()
            .zip(self.active_document().map(|(asset, _)| asset))
            .and_then(|key| self.authoring.blueprint_author.graph_targets.get(&key).copied())
    }
    /// View routing only. The owning Adapter validates graph existence and permissions.
    pub fn select_blueprint_graph_target(&mut self, graph: GraphTarget) -> bool {
        let Some(key) = self
            .current_project_id()
            .zip(self.active_document().map(|(asset, _)| asset))
        else {
            return false;
        };
        if self.blueprint_graph_target() == Some(graph) {
            return false;
        }
        self.authoring.blueprint_author.graph_targets.insert(key, graph);
        self.authoring.blueprint_author.snapshot = None;
        self.authoring.blueprint_author.attempted = None;
        self.authoring.blueprint_author.selected = None;
        self.authoring.blueprint_author.selected_nodes.clear();
        self.authoring.blueprint_author.created_selection = None;
        self.authoring.blueprint_author.applied_receipt = None;
        self.authoring.blueprint_author.error = None;
        // The complete key retires presentation. Do not bump the shared dispatch guard:
        // that would cancel a confirmed write still preparing on the worker.
        true
    }

    pub(in crate::project_controller) fn blueprint_author_has_error(&self) -> bool {
        self.authoring.blueprint_author.error.is_some()
    }

    pub(super) fn blueprint_key(&self) -> Option<(ProjectId, AssetId, u64, Option<GraphTarget>)> {
        let (asset, kind) = self.active_document()?;
        if kind != EditorKind::Blueprint
            && !(matches!(
                kind,
                EditorKind::Ui | EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect
            ) && (self
                .authoring.blueprint_author
                .graph_targets
                .get(&(self.current_project_id()?, asset))
                .is_some_and(|target| matches!(target, GraphTarget::Definition { .. }))
                || self
                    .authoring.blueprint_author
                    .owner_graph_requested
                    .contains(&(self.current_project_id()?, asset))))
        {
            return None;
        }
        Some((
            self.current_project_id()?,
            asset,
            self.document_revision?.value(),
            self.blueprint_graph_target(),
        ))
    }
    pub fn blueprint_snapshot(&self) -> Option<&BlueprintAuthorSnapshot> {
        let key = self.blueprint_key()?;
        self.authoring.blueprint_author.snapshot.as_deref().filter(|s| {
            (
                s.project,
                s.asset,
                s.project_revision.value(),
                Some(s.graph),
            ) == key
        })
    }
    /// Activate a retained graph without a new author read when the exact
    /// intervening Scene edits cannot affect its Catalog dependency closure.
    pub(in crate::project_controller) fn try_rebase_retained_blueprint(
        &mut self,
        asset: AssetId,
        current: &ProjectExplorerSnapshot,
    ) -> bool {
        let Some(snapshot) = self.authoring.blueprint_author.snapshot.as_ref() else {
            return false;
        };
        if self.authoring.blueprint_author.pending_edit || self.authoring.blueprint_author.error.is_some() {
            return false;
        }
        let target_revision = ProjectRevision::new(current.generation);
        if snapshot.project == current.project_id
            && snapshot.asset == asset
            && snapshot.project_revision == target_revision
        {
            let graph = snapshot.graph;
            self.authoring.blueprint_author.attempted =
                Some((current.project_id, asset, current.generation, Some(graph)));
            return true;
        }
        if snapshot.project != current.project_id
            || snapshot.asset != asset
            || snapshot.project_revision.value() > target_revision.value()
        {
            return false;
        }
        let Some(changed_assets) = self.verified_changed_assets(
            current.project_id,
            snapshot.project_revision,
            target_revision,
        ) else {
            return false;
        };
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        let Ok(catalog) = session.current_catalog() else {
            return false;
        };
        // 允许纯蓝图及 UI/场景/预制体内嵌蓝图在无关场景改动时保留快照并重定基
        let asset_supports_blueprint_rebase = |kind: &AssetKind| {
            matches!(
                kind,
                AssetKind::Blueprint | AssetKind::Scene | AssetKind::Prefab | AssetKind::Effect
            ) || matches!(kind, AssetKind::Custom(custom) if custom == "ui" || custom == "cell.effect")
        };
        if catalog.project_id != current.project_id
            || !session.current_explorer_snapshot().is_ok_and(|latest| {
                latest.project_id == current.project_id && latest.generation == current.generation
            })
            || catalog.assets.get(&asset).is_none_or(|record| {
                record.id != asset || !asset_supports_blueprint_rebase(&record.kind)
            })
            || changed_assets.contains(&asset)
            || changed_assets.iter().any(|changed| {
                catalog
                    .assets
                    .get(changed)
                    .is_none_or(|record| record.id != *changed || record.kind != AssetKind::Scene)
            })
            || super::scoped_invalidation::dependent_closure(changed_assets, &catalog.dependencies)
                .contains(&asset)
        {
            return false;
        }
        let graph = snapshot.graph;
        Arc::make_mut(
            self.authoring.blueprint_author
                .snapshot
                .as_mut()
                .expect("checked snapshot"),
        )
        .project_revision = target_revision;
        self.authoring.blueprint_author.attempted =
            Some((current.project_id, asset, current.generation, Some(graph)));
        true
    }
    pub fn blueprint_applied_receipt(
        &self,
    ) -> Option<crate::blueprint_actions::BlueprintAppliedReceipt> {
        let receipt = self.authoring.blueprint_author.applied_receipt?;
        self.blueprint_edit_context()
            .filter(|current| *current == receipt.after)
            .map(|_| receipt)
    }
    /// Install an exact accepted document edit from its resident author source. A background
    /// recovery publication and the command ticket are still consumed by CommandCompleted.
    pub(in crate::project_controller) fn try_apply_document_blueprint_result(
        &mut self,
        result: &cell_project::ProjectCommandResult,
    ) -> bool {
        let Some(source) = self
            .session
            .as_ref()
            .and_then(|source| source.document_session())
        else {
            return false;
        };
        let Some((project, asset, _, Some(target))) = self.blueprint_key() else {
            return false;
        };
        // Navigation retains the previous graph's declarations. They can prove the
        // owner revision of a submitted edit, but cannot supply the new graph's body.
        let baseline = self.authoring.blueprint_author.snapshot.as_deref();
        let Some(baseline) = baseline else {
            return false;
        };
        let [
            cell_project::ProjectChange::Semantic {
                asset: changed,
                before_author_revision: Some(before),
                after_author_revision: Some(after),
                diff,
            },
            cell_project::ProjectChange::WorkingCopyChanged {
                asset: dirty_asset,
                dirty,
            },
        ] = result.diff.changes.as_slice()
        else {
            return false;
        };
        if result.status != ProjectCommandStatus::AcceptedInSession
            || result.diff.to_revision != result.revision
            || result.diff.from_revision != baseline.project_revision
            || baseline.project != project
            || baseline.asset != asset
            || (*changed, *dirty_asset, *before) != (asset, asset, baseline.document_revision)
            || result.diff.from_revision.value().checked_add(1) != Some(result.revision.value())
        {
            return false;
        }
        let Ok(author) = source.current_open_document(asset) else {
            return false;
        };
        let from = cell_project::ProjectEditCursor {
            session: author.baseline.session(),
            seq: result.diff.from_revision.value(),
        };
        let to = cell_project::ProjectEditCursor {
            session: from.session,
            seq: result.revision.value(),
        };
        if author.baseline.project() != project
            || author.baseline.asset() != asset
            || author.baseline.project_revision() != result.revision
            || author.baseline.document_revision() != *after
            || author.dirty != *dirty
            || self.authoring.blueprint_author.read_lease
                != Some((self.session_binding_generation, Some(from)))
        {
            return false;
        }
        let Some(snapshot) = self.authoring.blueprint_author.snapshot.as_deref() else {
            // Keep the selected graph and reacquire it from the accepted owner.
            return source.current_revision().ok() == Some(result.revision)
                && self.reload_accepted_blueprint_owner(result.revision);
        };
        if snapshot.graph != target {
            return false;
        }
        let body = cell_project::ProjectDocumentBytes::from_working_state(author.working);
        let Some(graph) = blueprint_editor::project_working_graph(&body, target) else {
            return self.reload_accepted_blueprint_owner(result.revision);
        };
        if graph.asset() != asset {
            return false;
        }
        let geometry = verified_geometry_patches(snapshot, &graph, &result.diff.changes, *after);
        let content = if geometry.is_none() {
            verified_content_patches(snapshot, &graph, &result.diff.changes, *after)
        } else {
            None
        };
        let effect = if geometry.is_none() && content.is_none() {
            accepted_effect_graph(snapshot, &body, &diff.changes)
        } else {
            None
        };
        let before_context = BlueprintEditContext {
            project,
            asset,
            graph: target,
            project_revision: snapshot.project_revision,
            document_revision: *before,
        };
        // Another consumer may hold an immutable snapshot. Preserve it using COW
        // after checking the entire affected closure, before writing any fields.
        let GraphTarget::Definition {
            definition: def_id,
            graph: graph_id,
        } = target;
        if source.current_revision().ok() != Some(result.revision) {
            return false;
        }
        let structural_in_place_allowed = (self.active_document()
            == Some((asset, EditorKind::Blueprint))
            && snapshot.spatial_local_choices.is_empty())
            || (matches!(
                self.active_document(),
                Some((
                    active,
                    EditorKind::Ui | EditorKind::Scene | EditorKind::Prefab
                )) if active == asset
            ) && is_pure_blueprint_semantic_diff_without_library_import(diff));
        let structural_standalone = if effect.is_none()
            && geometry.is_none()
            && content.is_none()
            && structural_in_place_allowed
            && snapshot.effect_targets.is_empty()
            && snapshot.library_bindings.is_none()
            && graph.node_count() <= 4096
            && graph.connection_count() <= 16384
        {
            let graph_data = blueprint_editor::GraphData {
                nodes: graph.nodes().cloned().collect(),
                connections: graph.connections_iter().cloned().collect(),
                presentation: blueprint_editor::GraphPresentation {
                    nodes: graph
                        .nodes()
                        .filter_map(|node| {
                            graph
                                .node_presentation_override(node.id)
                                .map(|pres| (node.id, pres.clone()))
                        })
                        .collect(),
                    comments: graph.comments().map(|(id, c)| (id, c.clone())).collect(),
                    groups: graph.groups_iter().map(|(id, g)| (id, g.clone())).collect(),
                    group_pins: graph
                        .group_pins()
                        .map(|(id, gp)| (id, gp.clone()))
                        .collect(),
                    routes: graph.routes_iter().map(|(id, r)| (id, r.clone())).collect(),
                },
            };
            BlueprintEditor::from_graph_data(&graph_data).ok().map(|editor| {
                let definition = snapshot.author_definition.as_ref().and_then(|_| {
                    blueprint_editor::project_working_definition_for(&body, def_id)
                        .map(|working| Arc::new(working.materialize()))
                });
                (editor, definition)
            })
        } else {
            None
        };
        if effect.is_none()
            && geometry.is_none()
            && content.is_none()
            && structural_standalone.is_none()
            || content.as_ref().is_some_and(|patches| {
                snapshot
                    .author_definition
                    .as_ref()
                    .is_some_and(|definition| {
                        definition.graph(graph_id).is_none_or(|data| {
                            patches
                                .iter()
                                .any(|patch| !data.nodes.iter().any(|node| node.id == patch.id))
                        })
                    })
            })
        {
            return self.reload_accepted_blueprint_owner(result.revision);
        }
        let mut is_geometry_only = false;
        let mut structure_changed = false;
        let snapshot = Arc::make_mut(
            self.authoring.blueprint_author
                .snapshot
                .as_mut()
                .expect("checked snapshot"),
        );
        if let Some((projection, choices)) = effect {
            snapshot.document = Arc::new(projection.editor);
            snapshot.author_definition = projection.definition;
            snapshot.effect_targets = projection.effect_targets;
            snapshot.library_bindings = projection.library_bindings;
            snapshot.spatial_local_choices = choices;
            structure_changed = true;
        } else if let Some((nodes, groups)) = geometry {
            apply_geometry_patches(Arc::make_mut(&mut snapshot.document), &nodes, &groups);
            is_geometry_only = true;
        } else if let Some(nodes) = content {
            let document = Arc::make_mut(&mut snapshot.document);
            for patch in &nodes {
                if patch.title.is_some() {
                    structure_changed = true;
                }
                patch.apply(document.node_mut(patch.id).expect("verified node"));
            }
            if let Some(definition) = &mut snapshot.author_definition {
                let GraphTarget::Definition { graph: id, .. } = target;
                let data = &mut Arc::make_mut(definition)
                    .graphs
                    .iter_mut()
                    .find(|item| item.id == id)
                    .expect("installed definition graph")
                    .data;
                for patch in &nodes {
                    let node = data
                        .nodes
                        .iter_mut()
                        .find(|item| item.id == patch.id)
                        .expect("installed definition node");
                    if let Some((_, value)) = &patch.title {
                        node.title.clone_from(value);
                    }
                    if let Some((_, value)) = patch.enabled {
                        node.enabled = value;
                    }
                    if let Some((_, value)) = &patch.property {
                        node.property.clone_from(value);
                    }
                }
            }
        } else if let Some((editor, definition)) = structural_standalone {
            snapshot.document = Arc::new(editor);
            if let Some(definition) = definition {
                snapshot.author_definition = Some(definition);
            }
            structure_changed = true;
        } else {
            return false;
        }
        snapshot.project_revision = result.revision;
        snapshot.document_revision = *after;
        snapshot.dirty = author.dirty;
        let snapshot_doc = Arc::clone(&snapshot.document);
        let snapshot_doc_rev = snapshot.document_revision;
        let after_context = BlueprintEditContext {
            project_revision: result.revision,
            document_revision: *after,
            ..before_context
        };
        if structure_changed {
            self.authoring.blueprint_author.structure_revision = self
                .authoring
                .blueprint_author
                .structure_revision
                .wrapping_add(1);
            self.authoring
                .blueprint_author
                .selected_nodes
                .retain(|id| snapshot_doc.node(*id).is_some());
            if self
                .authoring
                .blueprint_author
                .selected
                .is_some_and(|id| snapshot_doc.node(id).is_none())
            {
                self.authoring.blueprint_author.selected =
                    self.authoring.blueprint_author.selected_nodes.last().copied();
            }
            if let Some((context, previous)) =
                self.authoring.blueprint_author.created_selection.take()
                && context.project == project
                && context.asset == asset
                && context.graph == target
                && context.document_revision < snapshot_doc_rev
            {
                let nodes = snapshot_doc
                    .nodes
                    .iter()
                    .map(|n| n.id)
                    .filter(|id| !previous.contains(id))
                    .collect::<Vec<_>>();
                if !nodes.is_empty() {
                    self.authoring.blueprint_author.selected = nodes.last().copied();
                    self.authoring.blueprint_author.selected_nodes = nodes;
                }
            }
        }
        self.authoring.blueprint_author.read_lease = Some((self.session_binding_generation, Some(to)));
        self.authoring.blueprint_author.applied_receipt =
            Some(crate::blueprint_actions::BlueprintAppliedReceipt {
                before: before_context,
                after: after_context,
            });
        self.authoring.blueprint_author.attempted =
            Some((project, asset, result.revision.value(), Some(target)));
        self.document_revision = Some(result.revision);
        self.authoring.blueprint_author.error = None;
        if is_geometry_only {
            self.advance_blueprint_capabilities_for_local_edit(
                before_context,
                after_context,
                Some(to),
            );
        }
        true
    }

    /// SaveAll advances the project sequence while preserving the author document revision.
    /// Keep the installed body and selection only when the same authorized view certifies
    /// that exact edge. The ordinary completion still consumes the publication and ticket.
    pub(in crate::project_controller) fn retain_document_blueprint_after_save(
        &mut self,
        result: &cell_project::ProjectCommandResult,
    ) {
        use cell_project::ProjectChange;
        if result.status != ProjectCommandStatus::Applied
            || result.diff.to_revision != result.revision
            || result.diff.from_revision.value().checked_add(1) != Some(result.revision.value())
            || result.diff.changes.is_empty()
            || !result.diff.changes.iter().all(|change| {
                matches!(
                    change,
                    ProjectChange::SettingsSavedSelectionChanged { .. }
                        | ProjectChange::ResourceSavedSelectionChanged { .. }
                        | ProjectChange::AssetRevisionChanged { .. }
                        | ProjectChange::WorkingCopyChanged { dirty: false, .. }
                )
            })
        {
            return;
        }
        let Some((project, asset, _, Some(graph))) = self.blueprint_key() else {
            return;
        };
        let Some(snapshot) = self.authoring.blueprint_author.snapshot.as_mut() else {
            return;
        };
        let Some(source) = self.session.as_ref().and_then(|s| s.document_session()) else {
            return;
        };
        let Ok(author) = source.current_open_document(asset) else {
            return;
        };
        let from = cell_project::ProjectEditCursor {
            session: author.baseline.session(),
            seq: result.diff.from_revision.value(),
        };
        if (snapshot.project, snapshot.asset, snapshot.graph) != (project, asset, graph)
            || snapshot.project_revision != result.diff.from_revision
            || author.baseline.project() != project
            || author.baseline.asset() != asset
            || author.baseline.project_revision() != result.revision
            || author.baseline.document_revision() != snapshot.document_revision
            || author.dirty
            || self.authoring.blueprint_author.read_lease
                != Some((self.session_binding_generation, Some(from)))
            || source.current_revision().ok() != Some(result.revision)
        {
            return;
        }
        let to = cell_project::ProjectEditCursor {
            seq: result.revision.value(),
            ..from
        };
        let snapshot = Arc::make_mut(snapshot);
        snapshot.project_revision = result.revision;
        snapshot.dirty = false;
        self.authoring.blueprint_author.read_lease = Some((self.session_binding_generation, Some(to)));
        self.authoring.blueprint_author.attempted =
            Some((project, asset, result.revision.value(), Some(graph)));
    }

    /// Only reached after matching the resident project, session, graph and exact version
    /// edge. Retain selection IDs while the new graph is read. Loaded checks each ID
    /// on that graph; no command or stale view becomes authorized during the read.
    pub(super) fn reload_accepted_blueprint_owner(&mut self, revision: ProjectRevision) -> bool {
        self.document_revision = Some(revision);
        self.authoring.blueprint_author.attempted = None;
        self.authoring.blueprint_author.applied_receipt = None;
        true
    }
    pub fn blueprint_selected_node(&self) -> Option<NodeId> {
        self.blueprint_snapshot()
            .and(self.authoring.blueprint_author.selected)
    }
    pub fn blueprint_select_node(&mut self, node: Option<NodeId>) -> ProjectControllerOutcome {
        self.blueprint_select_nodes(node.into_iter().collect(), node)
    }
    pub fn blueprint_selected_nodes(&self) -> Vec<NodeId> {
        self.blueprint_snapshot()
            .map(|_| self.authoring.blueprint_author.selected_nodes.clone())
            .unwrap_or_default()
    }
    pub fn blueprint_select_nodes(
        &mut self,
        mut nodes: Vec<NodeId>,
        primary: Option<NodeId>,
    ) -> ProjectControllerOutcome {
        if self.author_surface_suspended() {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "蓝图作者表面当前未激活",
            );
        }
        nodes.sort_unstable();
        nodes.dedup();
        if nodes.iter().any(|id| {
            !self
                .blueprint_snapshot()
                .is_some_and(|s| s.document.node(*id).is_some())
        }) {
            return outcome("蓝图节点已不可用");
        }
        self.authoring.blueprint_author.selected = primary
            .filter(|id| nodes.contains(id))
            .or_else(|| nodes.last().copied());
        self.authoring.blueprint_author.selected_nodes = nodes;
        self.authoring.blueprint_author.created_selection = None;
        outcome("已选择蓝图节点")
    }
    /// Immutable author fragment; copying also works in an authorized read-only session.
    pub fn blueprint_copy_fragment(&self, nodes: &[NodeId]) -> Result<String, String> {
        let snapshot = self.blueprint_snapshot().ok_or("蓝图作者文档尚未加载")?;
        blueprint_editor::copy_blueprint_fragment_with_context(
            &snapshot.document,
            snapshot
                .author_definition
                .as_ref()
                .map_or(&[], |definition| definition.library_imports.as_slice()),
            nodes,
        )
        .map_err(|e| e.to_string())
    }
    pub fn blueprint_status(&self) -> String {
        if self.blueprint_key().is_none() {
            return "从 Projects 打开 Blueprint 资源".into();
        }
        if self.authoring.blueprint_author.attempted == self.blueprint_key()
            && let Some(error) = &self.authoring.blueprint_author.error
        {
            return error.clone();
        }
        match self.blueprint_snapshot() {
            Some(s) => format!(
                "{} 个节点 · {} 条连接{}",
                s.document.nodes.len(),
                s.document.connections.len(),
                if s.dirty { " · 未保存" } else { "" }
            ),
            None => "正在读取 Blueprint…".into(),
        }
    }
}
