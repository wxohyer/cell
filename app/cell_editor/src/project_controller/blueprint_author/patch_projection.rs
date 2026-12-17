//! 蓝图编辑交付载荷、图切片读取与几何/内容差异补丁校验投影。

use super::*;

// A single worker receipt delivers both the accepted author graph and its UI projection.
// These are query results, not another author state or GUI-only write path.
pub(in crate::project_controller) enum BlueprintEditDelivery {
    Full {
        snapshot: Arc<BlueprintAuthorSnapshot>,
        model: ProjectExplorerModel,
        metadata: Vec<(AssetId, String, EditorKind)>,
        projection: BrowserProjection,
    },
    Local {
        snapshot: Arc<BlueprintAuthorSnapshot>,
        property: bool,
    },
}
pub(super) async fn read_blueprint_snapshot(
    session: &dyn ProjectSessionPort,
    key: (ProjectId, AssetId, u64, Option<GraphTarget>),
    select_initial: bool,
) -> Result<Arc<BlueprintAuthorSnapshot>, ProjectSessionPortError> {
    let author = session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: key.0,
                asset: key.1,
                expected_project_revision: ProjectRevision::new(key.2),
                max_bytes: 32 * 1024 * 1024,
            },
            OperationContext::default(),
        )
        .await?;
    let fail = |message: String| {
        ProjectSessionPortError::new(
            ProjectSessionErrorCode::InvalidRequest,
            "Blueprint display",
            message,
        )
    };
    if author.project != key.0 || author.asset != key.1 || author.project_revision.value() != key.2
    {
        return Err(fail("Blueprint 作者文档身份不一致".into()));
    }
    let projection = super::author_graph::decode_owner_graph(
        &author.document.domain,
        &author.document.bytes,
        if select_initial { None } else { key.3 },
    )?;
    let graph = projection.graph;
    let document = projection.editor;
    if document.nodes.len() > 4096 || document.connections.len() > 16384 {
        return Err(fail("Blueprint 超出当前显示预算".into()));
    }
    Ok(Arc::new(BlueprintAuthorSnapshot {
        graph,
        project: key.0,
        asset: key.1,
        project_revision: author.project_revision,
        document_revision: author.document.revision,
        document: Arc::new(document),
        attachment_slot: projection.attachment_slot,
        author_definition: projection.definition,
        library_bindings: projection.library_bindings,
        effect_targets: projection.effect_targets,
        spatial_local_choices: super::author_graph::spatial_local_choices(
            &author.document.domain,
            &author.document.bytes,
            key.1,
        )?,
        dirty: author.document.dirty,
        #[cfg(feature = "memory-authoring-test")]
        edit_cursor: None,
    }))
}

#[cfg(feature = "memory-authoring-test")]
pub(super) async fn read_blueprint_session_snapshot(
    session: &dyn ProjectSessionPort,
    key: (ProjectId, AssetId, u64, Option<GraphTarget>),
    expected_cursor: Option<cell_project::ProjectEditCursor>,
    select_initial: bool,
) -> Result<Arc<BlueprintAuthorSnapshot>, ProjectSessionPortError> {
    let context = OperationContext::default();
    let advertised_cursor =
        crate::run_input::read_with_backoff(&context, || async { session.author_cursor() }).await?;
    let cursor =
        crate::run_input::read_with_backoff(&context, || async { session.edit_cursor() }).await?;
    if advertised_cursor.is_some_and(|advertised| advertised != cursor)
        || expected_cursor
            .is_some_and(|expected| expected != cursor || advertised_cursor != Some(expected))
    {
        return Err(blueprint_failure(
            ProjectSessionErrorCode::RevisionConflict,
            "Blueprint 会话编辑序列已变化",
        ));
    }
    let revision = ProjectRevision::new(key.2);
    match crate::run_input::read_with_backoff(&context, || async {
        session.session_author_image(key.0, key.1, revision, cursor, 32 * 1024 * 1024)
    })
    .await
    {
        Ok(image) => {
            if image.project != key.0
                || image.asset != key.1
                || image.published_revision != revision
                || image.cursor != cursor
            {
                return Err(blueprint_failure(
                    ProjectSessionErrorCode::InvalidTarget,
                    "Blueprint 会话作者映像身份不一致",
                ));
            }
            let projection = super::author_graph::decode_owner_graph(
                &image.document.domain,
                &image.document.bytes,
                if select_initial { None } else { key.3 },
            )?;
            let graph = projection.graph;
            let document = projection.editor;
            if document.nodes.len() > 4096 || document.connections.len() > 16384 {
                return Err(blueprint_failure(
                    ProjectSessionErrorCode::BudgetExceeded,
                    "Blueprint 超出显示预算",
                ));
            }
            Ok(Arc::new(BlueprintAuthorSnapshot {
                graph,
                project: key.0,
                asset: key.1,
                project_revision: revision,
                document_revision: image.document.revision,
                document: Arc::new(document),
                attachment_slot: projection.attachment_slot,
                author_definition: projection.definition,
                library_bindings: projection.library_bindings,
                effect_targets: projection.effect_targets,
                spatial_local_choices: super::author_graph::spatial_local_choices(
                    &image.document.domain,
                    &image.document.bytes,
                    key.1,
                )?,
                dirty: image.document.dirty,
                edit_cursor: Some(cursor),
            }))
        }
        Err(error) if error.code() == ProjectSessionErrorCode::Unsupported => {
            let snapshot = read_blueprint_snapshot(session, key, select_initial).await?;
            if crate::run_input::read_with_backoff(&context, || async { session.edit_cursor() })
                .await?
                != cursor
            {
                return Err(blueprint_failure(
                    ProjectSessionErrorCode::RevisionConflict,
                    "Blueprint 读取期间会话编辑序列已变化",
                ));
            }
            Ok(Arc::new(BlueprintAuthorSnapshot {
                edit_cursor: Some(cursor),
                ..(*snapshot).clone()
            }))
        }
        Err(error) => Err(error),
    }
}

/// Install authoritative scalar receipts into disposable projections. No body read,
/// JSON document codec or whole-graph semantic comparison occurs on this path.
#[cfg(feature = "memory-authoring-test")]
pub(super) fn read_blueprint_graph_slice(
    session: &dyn ProjectSessionPort,
    key: (ProjectId, AssetId, u64, Option<GraphTarget>),
    cursor: cell_project::ProjectEditCursor,
    baseline: &BlueprintAuthorSnapshot,
) -> Result<
    Option<(
        Arc<BlueprintAuthorSnapshot>,
        cell_project::ProjectAuthorRootLease,
    )>,
    ProjectSessionPortError,
> {
    if baseline.project != key.0
        || baseline.asset != key.1
        || baseline.project_revision.value() != key.2
        || baseline.edit_cursor != Some(cursor)
    {
        return Ok(None);
    }
    let Some(target) = key.3 else { return Ok(None) };
    let lease = session.session_author_root_lease(
        key.0,
        key.1,
        ProjectRevision::new(key.2),
        cursor,
        32 * 1024 * 1024,
    )?;
    if lease.author_revision() != baseline.document_revision {
        return Ok(None);
    }
    let Some(schema) = lease.working_schema() else {
        return Ok(None);
    };
    let Some(component) = lease.read_component(session, schema)? else {
        return Ok(None);
    };
    let Some(definition) = blueprint_editor::working_definition_from_component(component) else {
        return Ok(None);
    };
    let Some(graph) = definition.graph(target) else {
        return Ok(None);
    };
    let mut editor = BlueprintEditor::new();
    for node in graph.nodes() {
        let Some(view) = graph.node_view(node.id) else {
            return Ok(None);
        };
        editor.nodes.push(view);
        if let Some(presentation) = graph.node_presentation_override(node.id) {
            editor
                .presentation
                .nodes
                .insert(node.id, presentation.clone());
        }
    }
    if editor.nodes.len() > 4096 || graph.connection_count() > 16384 {
        return Err(blueprint_failure(
            ProjectSessionErrorCode::BudgetExceeded,
            "Blueprint 超出显示预算",
        ));
    }
    for edge in graph.connections_iter() {
        let Some(from) = editor.node(edge.from_node) else {
            return Ok(None);
        };
        let Some(to) = editor.node(edge.to_node) else {
            return Ok(None);
        };
        let (Some(from_pin), Some(to_pin)) =
            (from.pin_index(edge.from_pin), to.pin_index(edge.to_pin))
        else {
            return Ok(None);
        };
        let Some(pin) = from.pin(from_pin) else {
            return Ok(None);
        };
        editor
            .connections
            .push(blueprint_editor::BlueprintConnection {
                from_node: edge.from_node,
                from_pin,
                to_node: edge.to_node,
                to_pin,
                data_type: pin.data_type,
            });
    }
    editor.presentation.comments = graph
        .comments()
        .map(|(id, value)| (id, value.clone()))
        .collect();
    // Explicit display DTO construction stays here; never collect in a lease getter.
    editor.presentation.groups = graph
        .groups_iter()
        .map(|(id, group)| (id, group.clone()))
        .collect();
    editor.presentation.group_pins = graph
        .group_pins()
        .map(|(id, value)| (id, value.clone()))
        .collect();
    editor.presentation.routes = graph
        .routes_iter()
        .map(|(id, route)| (id, route.clone()))
        .collect();
    let mut snapshot = baseline.clone();
    snapshot.graph = target;
    snapshot.document = Arc::new(editor);
    snapshot.dirty = lease.dirty();
    Ok(Some((Arc::new(snapshot), lease)))
}

#[cfg(feature = "memory-authoring-test")]
pub(super) fn project_session_blueprint_fields(
    session: &dyn ProjectSessionPort,
    baseline: &BlueprintAuthorSnapshot,
    accepted: &cell_project::ProjectSessionEditResult,
) -> Result<
    Option<(
        blueprint_editor_frontend::geometry_receipt::BlueprintGeometryReceipt,
        cell_project::ProjectAuthorRootLease,
    )>,
    ProjectSessionPortError,
> {
    if accepted.status != cell_project::ProjectSessionEditStatus::AcceptedInSession
        || accepted.from.session != accepted.to.session
        || accepted.from.seq >= accepted.to.seq
        || baseline.edit_cursor != Some(accepted.from)
    {
        return Ok(None);
    }
    let lease = session.session_author_root_lease(
        baseline.project,
        baseline.asset,
        accepted.published_revision,
        accepted.to,
        32 * 1024 * 1024,
    )?;
    let Some(schema) = lease.working_schema() else {
        return Ok(None);
    };
    let Some(component) = lease.read_component(session, schema)? else {
        return Ok(None);
    };
    let Some(definition) = blueprint_editor::working_definition_from_component(component) else {
        return Ok(None);
    };
    let Some(graph) = definition.graph(baseline.graph) else {
        return Ok(None);
    };
    let Some((node_patches, group_patches)) =
        verified_geometry_patches(baseline, &graph, &accepted.changes, lease.author_revision())
    else {
        return Ok(None);
    };
    let before = BlueprintEditContext {
        project: baseline.project,
        asset: baseline.asset,
        graph: baseline.graph,
        project_revision: baseline.project_revision,
        document_revision: baseline.document_revision,
    };
    let after = BlueprintEditContext {
        project: lease.project(),
        asset: lease.asset(),
        graph: baseline.graph,
        project_revision: lease.published_revision(),
        document_revision: lease.author_revision(),
    };
    Ok(Some((
        blueprint_editor_frontend::geometry_receipt::BlueprintGeometryReceipt {
            before,
            after,
            nodes: node_patches,
            groups: group_patches,
            before_source: Arc::downgrade(&baseline.document),
            from: accepted.from,
            to: accepted.to,
            root: lease.root_identity(),
        },
        lease,
    )))
}

/// Effect 的整理命令（包含 Reroute）交付整图和宿主记录，而非局部坐标。
/// 从同一份已接受的作者根重投影，不能只替换路径并沿用旧的声明、绑定和选择器。
pub(super) fn accepted_effect_graph(
    snapshot: &BlueprintAuthorSnapshot,
    body: &cell_project::ProjectDocumentBytes,
    changes: &[SemanticChange],
) -> Option<(
    super::author_graph::AuthorGraphProjection,
    Vec<super::author_graph::SpatialLocalChoice>,
)> {
    if !changes.iter().any(|change| matches!(change,
        SemanticChange::PropertyChanged { target, property, .. }
        if property.as_str() == "effect.document" && *target == scene_editor::effect_root_ref(snapshot.asset)
    )) {
        return None;
    }
    let root = scene_editor::EffectAdapter::working_document(
        snapshot.asset,
        body.working_state()?.as_ref(),
    )?;
    let cell_3d::asset::AssetData::Effect(effect) = &root.data else {
        return None;
    };
    let projection = super::author_graph::project_effect(effect, Some(snapshot.graph)).ok()?;
    if projection.attachment_slot != snapshot.attachment_slot
        || projection.editor.nodes.len() > 4096
        || projection.editor.connections.len() > 16384
    {
        return None;
    }
    let choices = super::author_graph::effect_local_choices(effect, snapshot.asset).ok()?;
    Some((projection, choices))
}

/// Derive presentation patches only from exact before/after values in the owning working graph.
pub(super) type GeometryPatches = (
    Vec<blueprint_editor_frontend::geometry_receipt::BlueprintGeometryNodePatch>,
    Vec<blueprint_editor_frontend::geometry_receipt::BlueprintGeometryGroupPatch>,
);

pub(super) fn apply_geometry_patches(
    editor: &mut BlueprintEditor,
    nodes: &[blueprint_editor_frontend::geometry_receipt::BlueprintGeometryNodePatch],
    groups: &[blueprint_editor_frontend::geometry_receipt::BlueprintGeometryGroupPatch],
) {
    for patch in nodes {
        let node = editor.node_mut(patch.id).expect("prepared existing node");
        node.position = patch.after_position;
        node.size = patch.after_size;
        if let Some(presentation) = &patch.after_presentation {
            editor
                .presentation
                .nodes
                .insert(patch.id, presentation.clone());
        } else {
            editor.presentation.nodes.remove(&patch.id);
        }
    }
    for patch in groups {
        editor
            .presentation
            .groups
            .insert(patch.id, patch.after.clone());
    }
}

pub(super) fn verified_geometry_patches(
    baseline: &BlueprintAuthorSnapshot,
    graph: &blueprint_editor::BlueprintWorkingGraph,
    changes: &[cell_project::ProjectChange],
    after_revision: u64,
) -> Option<GeometryPatches> {
    let mut nodes = BTreeMap::new();
    let mut groups = BTreeSet::new();
    let mut axes = BTreeSet::new();
    #[allow(unused_mut)] // Embedded UI aliases are available on memory-authoring builds.
    let mut ui_fields = false;
    for change in changes {
        match change {
            cell_project::ProjectChange::WorkingCopyChanged { asset, .. }
                if *asset == baseline.asset => {}
            cell_project::ProjectChange::Semantic {
                asset,
                diff,
                before_author_revision,
                after_author_revision,
            } if *asset == baseline.asset
                && *before_author_revision == Some(baseline.document_revision)
                && *after_author_revision == Some(after_revision) =>
            {
                for change in &diff.changes {
                    if let SemanticChange::PropertyChanged {
                        target,
                        property,
                        before: Some(SemanticValue::Number(before)),
                        after: Some(SemanticValue::Number(after)),
                    } = change
                        && matches!(
                            property.as_str(),
                            "blueprint.position_x"
                                | "blueprint.position_y"
                                | "blueprint.width"
                                | "blueprint.height"
                        )
                    {
                        let Some((owner, target_graph, node)) =
                            blueprint_editor::parse_node_target(target)
                        else {
                            return None;
                        };
                        if owner != baseline.asset.into_raw() || target_graph != baseline.graph {
                            return None;
                        }
                        let (Some(old), Some(new)) =
                            (baseline.document.node(node), graph.node_presentation(node))
                        else {
                            return None;
                        };
                        let (old_value, new_value) = match property.as_str() {
                            "blueprint.position_x" => (old.position.x, new.position[0]),
                            "blueprint.position_y" => (old.position.y, new.position[1]),
                            "blueprint.width" => (old.size.x, new.size[0]),
                            "blueprint.height" => (old.size.y, new.size[1]),
                            _ => unreachable!("geometry property"),
                        };
                        if !before.is_finite()
                            || !after.is_finite()
                            || f64::from(old_value).to_bits() != before.to_bits()
                            || f64::from(new_value).to_bits() != after.to_bits()
                            || !axes.insert((node, property.clone()))
                        {
                            return None;
                        }
                        continue;
                    }
                    #[cfg(feature = "memory-authoring-test")]
                    if let SemanticChange::PropertyChanged {
                        target, property, ..
                    } = change
                        && matches!(
                            property.as_str(),
                            "ui.text" | "ui.name" | "ui.visible" | "ui.attributes"
                        )
                        && super::ui_author::ordinary_ui_target(baseline.asset, target)
                    {
                        ui_fields = true;
                        continue;
                    }
                    #[cfg(feature = "memory-authoring-test")]
                    if let SemanticChange::NodeEnabledChanged {
                        target,
                        before,
                        after,
                    } = change
                        && before != after
                        && super::ui_author::ordinary_ui_target(baseline.asset, target)
                    {
                        ui_fields = true;
                        continue;
                    }
                    #[cfg(feature = "memory-authoring-test")]
                    if let SemanticChange::NodeUpdated { before, after } = change
                        && super::ui_author::ordinary_ui_node_update(before, after)
                        && super::ui_author::ordinary_ui_target(baseline.asset, &after.reference)
                    {
                        ui_fields = true;
                        continue;
                    }
                    let SemanticChange::PropertyChanged {
                        target,
                        property,
                        before: Some(SemanticValue::Text(before)),
                        after: Some(SemanticValue::Text(after)),
                    } = change
                    else {
                        return None;
                    };
                    match property.as_str() {
                        "behavior.node_presentation" => {
                            let Some((owner, target_graph, node)) =
                                blueprint_editor::parse_node_target(target)
                            else {
                                return None;
                            };
                            if owner != baseline.asset.into_raw() || target_graph != baseline.graph
                            {
                                return None;
                            }
                            let Ok(before) = serde_json::from_str::<
                                Option<blueprint_editor::NodePresentation>,
                            >(before) else {
                                return None;
                            };
                            if baseline.document.presentation.nodes.get(&node) != before.as_ref() {
                                return None;
                            }
                            let Ok(after) = serde_json::from_str::<
                                Option<blueprint_editor::NodePresentation>,
                            >(after) else {
                                return None;
                            };
                            if graph.node_presentation_override(node) != after.as_ref() {
                                return None;
                            }
                            nodes.insert(node, after.is_some());
                        }
                        "behavior.group_presentation" => {
                            #[derive(serde::Deserialize)]
                            struct Image {
                                id: blueprint_editor::PresentationId,
                                group: blueprint_editor::CollapsedGroup,
                            }
                            if *target
                                != blueprint_editor::graph_semantic_ref(
                                    baseline.asset.into_raw(),
                                    baseline.graph,
                                )
                            {
                                return None;
                            }
                            let Ok(before) = serde_json::from_str::<Image>(before) else {
                                return None;
                            };
                            if baseline.document.presentation.groups.get(&before.id)
                                != Some(&before.group)
                            {
                                return None;
                            }
                            let Ok(after) = serde_json::from_str::<Image>(after) else {
                                return None;
                            };
                            let mut geometry_only = before.group.clone();
                            geometry_only.position = after.group.position;
                            if before.id != after.id
                                || geometry_only != after.group
                                || graph.group(after.id) != Some(&after.group)
                            {
                                return None;
                            }
                            groups.insert(before.id);
                        }
                        _ => return None,
                    }
                }
            }
            _ => return None,
        }
    }
    if axes.iter().any(|(node, _)| !nodes.contains_key(node)) {
        return None;
    }
    if nodes.is_empty() && groups.is_empty() && !ui_fields {
        return None;
    }
    if ui_fields && (!nodes.is_empty() || !groups.is_empty()) {
        return None;
    }
    let mut node_patches = Vec::with_capacity(nodes.len());
    for (node, _has_presentation) in nodes {
        let Some(old) = baseline.document.node(node) else {
            return None;
        };
        let Some(after_layout) = graph.node_presentation(node) else {
            return None;
        };
        node_patches.push(
            blueprint_editor_frontend::geometry_receipt::BlueprintGeometryNodePatch {
                id: node,
                before_position: old.position,
                before_size: old.size,
                before_presentation: baseline.document.presentation.nodes.get(&node).cloned(),
                after_position: math::Vec2::new(after_layout.position[0], after_layout.position[1]),
                after_size: math::Vec2::new(after_layout.size[0], after_layout.size[1]),
                after_presentation: graph.node_presentation_override(node).cloned(),
            },
        );
    }
    let mut group_patches = Vec::with_capacity(groups.len());
    for group in groups {
        let Some(before) = baseline.document.presentation.groups.get(&group) else {
            return None;
        };
        let Some(after) = graph.group(group) else {
            return None;
        };
        group_patches.push(
            blueprint_editor_frontend::geometry_receipt::BlueprintGeometryGroupPatch {
                id: group,
                before: before.clone(),
                after: after.clone(),
            },
        );
    }
    Some((node_patches, group_patches))
}

/// This only qualifies a deferred local read, never a write or a completed
/// projection. Full typed preparation still proves every before/after field.
#[cfg(feature = "memory-authoring-test")]
pub(super) fn blueprint_local_projection_diff_scope(
    baseline: &BlueprintAuthorSnapshot,
    accepted: &cell_project::ProjectSessionEditResult,
) -> bool {
    if accepted.status != cell_project::ProjectSessionEditStatus::AcceptedInSession
        || accepted.from.session != accepted.to.session
        || accepted.from.seq >= accepted.to.seq
    {
        return false;
    }
    let node = |target: &cell_semantics::SemanticRef| {
        blueprint_editor::parse_node_target(target).is_some_and(|(owner, graph, id)| {
            owner == baseline.asset.into_raw()
                && graph == baseline.graph
                && baseline.document.node(id).is_some()
        })
    };
    let pin = |target: &cell_semantics::SemanticRef| {
        blueprint_editor::parse_pin_target(target).is_some_and(|(owner, graph, id, pin)| {
            owner == baseline.asset.into_raw()
                && graph == baseline.graph
                && baseline
                    .document
                    .node(id)
                    .is_some_and(|node| node.pin_index(pin).is_some())
        })
    };
    let mut semantic = false;
    accepted.changes.iter().all(|change| match change {
        cell_project::ProjectChange::WorkingCopyChanged { asset, .. } => *asset == baseline.asset,
        cell_project::ProjectChange::Semantic {
            asset,
            diff,
            before_author_revision,
            ..
        } => {
            semantic |= !diff.changes.is_empty();
            *asset == baseline.asset
                && *before_author_revision == Some(baseline.document_revision)
                && diff.changes.iter().all(|change| match change {
                    SemanticChange::PropertyChanged {
                        target,
                        property,
                        before: Some(_),
                        after: Some(_),
                    } => {
                        if property.as_str() == "behavior.group_presentation" {
                            *target
                                == blueprint_editor::graph_semantic_ref(
                                    baseline.asset.into_raw(),
                                    baseline.graph,
                                )
                        } else {
                            node(target)
                                && matches!(
                                    property.as_str(),
                                    "blueprint.position_x"
                                        | "blueprint.position_y"
                                        | "blueprint.width"
                                        | "blueprint.height"
                                        | "behavior.node_presentation"
                                        | "behavior.node_title"
                                        | "behavior.node_enabled"
                                        | "behavior.node_property"
                                        | "blueprint.title"
                                        | "blueprint.enabled"
                                        | "blueprint.value"
                                )
                        }
                    }
                    SemanticChange::NodeEnabledChanged {
                        target,
                        before,
                        after,
                    } => before != after && (node(target) || pin(target)),
                    SemanticChange::NodeUpdated { before, after } => {
                        before.reference == after.reference
                            && (node(&before.reference) || pin(&before.reference))
                    }
                    _ => false,
                })
        }
        _ => false,
    }) && semantic
}

#[cfg(feature = "memory-authoring-test")]
pub(super) fn close_blueprint_projection_cursor(
    session: &dyn ProjectSessionPort,
    expected: cell_project::ProjectEditCursor,
) -> Result<(), ProjectSessionPortError> {
    if session.author_cursor()? != Some(expected) {
        return Err(blueprint_failure(
            ProjectSessionErrorCode::RevisionConflict,
            "Blueprint accepted projection author cursor advanced",
        ));
    }
    Ok(())
}

#[cfg(feature = "memory-authoring-test")]
pub(super) fn project_session_blueprint_content(
    session: &dyn ProjectSessionPort,
    baseline: &BlueprintAuthorSnapshot,
    accepted: &cell_project::ProjectSessionEditResult,
) -> Result<
    Option<(
        blueprint_editor_frontend::content_receipt::BlueprintContentReceipt,
        cell_project::ProjectAuthorRootLease,
    )>,
    ProjectSessionPortError,
> {
    use blueprint_editor_frontend::content_receipt::BlueprintContentReceipt;
    if accepted.status != cell_project::ProjectSessionEditStatus::AcceptedInSession
        || accepted.from.session != accepted.to.session
        || accepted.from.seq >= accepted.to.seq
        || baseline.edit_cursor != Some(accepted.from)
    {
        return Ok(None);
    }
    let lease = session.session_author_root_lease(
        baseline.project,
        baseline.asset,
        accepted.published_revision,
        accepted.to,
        32 * 1024 * 1024,
    )?;
    let Some(schema) = lease.working_schema() else {
        return Ok(None);
    };
    let Some(component) = lease.read_component(session, schema)? else {
        return Ok(None);
    };
    let Some(definition) = blueprint_editor::working_definition_from_component(component) else {
        return Ok(None);
    };
    let Some(graph) = definition.graph(baseline.graph) else {
        return Ok(None);
    };
    let Some(patches) =
        verified_content_patches(baseline, &graph, &accepted.changes, lease.author_revision())
    else {
        return Ok(None);
    };
    let before = BlueprintEditContext {
        project: baseline.project,
        asset: baseline.asset,
        graph: baseline.graph,
        project_revision: baseline.project_revision,
        document_revision: baseline.document_revision,
    };
    let after = BlueprintEditContext {
        project: lease.project(),
        asset: lease.asset(),
        graph: baseline.graph,
        project_revision: lease.published_revision(),
        document_revision: lease.author_revision(),
    };
    Ok(Some((
        BlueprintContentReceipt {
            before,
            after,
            nodes: patches,
            before_source: Arc::downgrade(&baseline.document),
            from: accepted.from,
            to: accepted.to,
            root: lease.root_identity(),
        },
        lease,
    )))
}

pub(super) fn verified_content_patches(
    baseline: &BlueprintAuthorSnapshot,
    graph: &blueprint_editor::BlueprintWorkingGraph,
    changes: &[cell_project::ProjectChange],
    after_revision: u64,
) -> Option<Vec<blueprint_editor_frontend::content_receipt::BlueprintContentNodePatch>> {
    use blueprint_editor_frontend::content_receipt::{
        BlueprintContentNodePatch, property_image_matches,
    };
    let mut patches = BTreeMap::<NodeId, BlueprintContentNodePatch>::new();
    let mut mirrors = Vec::new();
    for change in changes {
        let diff = match change {
            cell_project::ProjectChange::WorkingCopyChanged { asset, .. }
                if *asset == baseline.asset =>
            {
                continue;
            }
            cell_project::ProjectChange::Semantic {
                asset,
                diff,
                before_author_revision,
                after_author_revision,
            } if *asset == baseline.asset
                && *before_author_revision == Some(baseline.document_revision)
                && *after_author_revision == Some(after_revision) =>
            {
                diff
            }
            _ => return None,
        };
        for change in &diff.changes {
            if let SemanticChange::PropertyChanged {
                target,
                property,
                before: Some(SemanticValue::Text(before)),
                after: Some(SemanticValue::Text(after)),
            } = change
                && matches!(
                    property.as_str(),
                    "behavior.node_title" | "behavior.node_enabled" | "behavior.node_property"
                )
            {
                let Some((owner, target_graph, id)) = blueprint_editor::parse_node_target(target)
                else {
                    return None;
                };
                if owner != baseline.asset.into_raw() || target_graph != baseline.graph {
                    return None;
                }
                let Some(old) = baseline.document.node(id) else {
                    return None;
                };
                let Some(new) = graph.node(id) else {
                    return None;
                };
                if new.template != old.template
                    || new.pins.len() != old.pin_count()
                    || new
                        .pins
                        .iter()
                        .enumerate()
                        .any(|(index, pin)| old.pin_id(index) != Some(*pin))
                    || new.dynamic_pins != old.dynamic_pins
                    || new.format_text_arguments != old.format_text_arguments
                    || graph.node_presentation_override(id)
                        != baseline.document.presentation.nodes.get(&id)
                {
                    return None;
                }
                let patch = patches.entry(id).or_insert(BlueprintContentNodePatch {
                    id,
                    title: None,
                    enabled: None,
                    property: None,
                });
                match property.as_str() {
                    "behavior.node_title" => {
                        let (Ok(a), Ok(b)) = (
                            serde_json::from_str::<String>(before),
                            serde_json::from_str::<String>(after),
                        ) else {
                            return None;
                        };
                        if a != old.title
                            || b != new.title
                            || a == b
                            || patch.title.replace((a, b)).is_some()
                        {
                            return None;
                        }
                    }
                    "behavior.node_enabled" => {
                        if matches!(
                            old.template,
                            blueprint_editor::NodeTemplate::FunctionEntry
                                | blueprint_editor::NodeTemplate::Return
                        ) {
                            return None;
                        }
                        let (Ok(a), Ok(b)) = (
                            serde_json::from_str::<bool>(before),
                            serde_json::from_str::<bool>(after),
                        ) else {
                            return None;
                        };
                        if a != old.enabled
                            || b != new.enabled
                            || a == b
                            || patch.enabled.replace((a, b)).is_some()
                        {
                            return None;
                        }
                    }
                    "behavior.node_property" => {
                        let (Ok(a), Ok(b)) = (
                            serde_json::from_str::<blueprint_editor::NodeProperty>(before),
                            serde_json::from_str::<blueprint_editor::NodeProperty>(after),
                        ) else {
                            return None;
                        };
                        if !property_image_matches(&a, &old.property)
                            || !property_image_matches(&b, &new.property)
                            || property_image_matches(&a, &b)
                            || !literal_property_keeps_binding_shape(old.template, &a, &b)
                            || patch.property.replace((a, b)).is_some()
                        {
                            return None;
                        }
                    }
                    _ => unreachable!(),
                }
            } else {
                mirrors.push(change);
            }
        }
    }
    if patches.is_empty() {
        return None;
    }
    for (id, patch) in &patches {
        let old = baseline.document.node(*id).expect("checked node");
        let new = graph.node(*id).expect("checked node");
        if patch.title.is_none() && old.title != new.title
            || patch.enabled.is_none() && old.enabled != new.enabled
            || patch.property.is_none() && !property_image_matches(&old.property, &new.property)
        {
            return None;
        }
    }
    let mirror_value = |patch: &BlueprintContentNodePatch,
                        name: &str,
                        before: &SemanticValue,
                        after: &SemanticValue|
     -> bool {
        match name {
            "blueprint.title" => patch.title.as_ref().is_some_and(|(a, b)| {
                *before == SemanticValue::Text(a.clone())
                    && *after == SemanticValue::Text(b.clone())
            }),
            "blueprint.enabled" => patch.enabled.is_some_and(|(a, b)| {
                *before == SemanticValue::Bool(a) && *after == SemanticValue::Bool(b)
            }),
            _ => patch.property.as_ref().is_some_and(|(a, b)| {
                let alias = |property| {
                    let value = blueprint_editor::BlueprintSemanticAdapter::property_semantic_value(
                        property,
                    );
                    match (name, value) {
                        ("blueprint.value", value) => Some(value),
                        (name, SemanticValue::Object(fields)) => fields
                            .into_iter()
                            .find_map(|(key, value)| (key.as_str() == name).then_some(value)),
                        _ => None,
                    }
                };
                alias(a).as_ref() == Some(before) && alias(b).as_ref() == Some(after)
            }),
        }
    };
    let mut enabled_mirrors = BTreeSet::new();
    for change in mirrors {
        match change {
            SemanticChange::PropertyChanged {
                target,
                property,
                before: Some(before),
                after: Some(after),
            } => {
                let Some((owner, target_graph, id)) = blueprint_editor::parse_node_target(target)
                else {
                    return None;
                };
                if owner != baseline.asset.into_raw()
                    || target_graph != baseline.graph
                    || !patches
                        .get(&id)
                        .is_some_and(|patch| mirror_value(patch, property.as_str(), before, after))
                {
                    return None;
                }
            }
            SemanticChange::NodeEnabledChanged {
                target,
                before,
                after,
            } => {
                let (owner, target_graph, id, pin) =
                    if let Some((owner, graph, id)) = blueprint_editor::parse_node_target(target) {
                        (owner, graph, id, None)
                    } else if let Some((owner, graph, id, pin)) =
                        blueprint_editor::parse_pin_target(target)
                    {
                        (owner, graph, id, Some(pin))
                    } else {
                        return None;
                    };
                if owner != baseline.asset.into_raw()
                    || target_graph != baseline.graph
                    || before == after
                    || !enabled_mirrors.insert(target)
                {
                    return None;
                }
                let Some(patch) = patches.get(&id) else {
                    return None;
                };
                let old = baseline.document.node(id).expect("checked node");
                let new = graph.node(id).expect("checked node");
                if patch.enabled != Some((*before, *after))
                    || old.enabled != *before
                    || new.enabled != *after
                    || pin.is_some_and(|pin| old.pin_index(pin).is_none())
                {
                    return None;
                }
            }
            SemanticChange::NodeUpdated { before, after } => {
                let (owner, target_graph, id, pin) = if let Some((owner, target_graph, id)) =
                    blueprint_editor::parse_node_target(&before.reference)
                {
                    (owner, target_graph, id, None)
                } else if let Some((owner, target_graph, id, pin)) =
                    blueprint_editor::parse_pin_target(&before.reference)
                {
                    (owner, target_graph, id, Some(pin))
                } else {
                    return None;
                };
                if owner != baseline.asset.into_raw()
                    || target_graph != baseline.graph
                    || before.reference != after.reference
                {
                    return None;
                }
                let Some(patch) = patches.get(&id) else {
                    return None;
                };
                let old = baseline.document.node(id).expect("checked node");
                let new = graph.node(id).expect("checked node");
                let mut old_state = before.state.clone();
                old_state.enabled = after.state.enabled;
                if old_state != after.state
                    || before.state.enabled != old.enabled
                    || after.state.enabled != new.enabled
                    || before.kind != after.kind
                    || before.description != after.description
                    || before.relations != after.relations
                    || before.affordances != after.affordances
                    || before.origin != after.origin
                    || before.properties.len() != after.properties.len()
                {
                    return None;
                }
                if let Some(pin) = pin {
                    if old.pin_index(pin).is_none()
                        || patch.enabled.is_none()
                        || before.label != after.label
                        || before.properties != after.properties
                    {
                        return None;
                    }
                } else {
                    if before.label != old.title || after.label != new.title {
                        return None;
                    }
                    if !before.properties.iter().all(|(key, value)| {
                        after.properties.get(key).is_some_and(|next| {
                            value.mutable == next.mutable
                                && value.sensitive == next.sensitive
                                && (value.value == next.value
                                    || mirror_value(patch, key.as_str(), &value.value, &next.value))
                        })
                    }) {
                        return None;
                    }
                }
            }
            _ => return None,
        }
    }
    Some(patches.into_values().collect())
}
