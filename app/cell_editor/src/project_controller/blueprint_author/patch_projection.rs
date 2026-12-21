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
    }))
}


/// Install authoritative scalar receipts into disposable projections. No body read,
/// JSON document codec or whole-graph semantic comparison occurs on this path.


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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct UiAuthoringRecordSegment {
    kind: String,
    value: serde_json::Value,
}

#[derive(serde::Deserialize)]
#[serde(tag = "presence", rename_all = "snake_case", deny_unknown_fields)]
enum UiAuthoringRecordValue {
    Missing,
    Present { value: serde_json::Value },
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct UiAuthoringRecordWitness {
    path: Vec<UiAuthoringRecordSegment>,
    record: UiAuthoringRecordValue,
}

fn parse_ui_blueprint_definition_key(
    path: &[UiAuthoringRecordSegment],
) -> Option<blueprint_editor::BlueprintDefinitionRecordKey> {
    let [s0, s1, s2, s3] = path else {
        return None;
    };
    if s0.kind != "key"
        || s0.value.as_str() != Some("attachment")
        || s1.kind != "key"
        || s1.value.as_str() != Some("source")
        || s2.kind != "key"
        || s2.value.as_str() != Some("definition")
        || s3.kind != "blueprint"
    {
        return None;
    }
    serde_json::from_value(s3.value.clone()).ok()
}

pub(in crate::project_controller) fn decode_ui_blueprint_record_change(
    expected_asset: Option<AssetId>,
    change: &SemanticChange,
) -> Option<(
    blueprint_editor::BlueprintDefinitionRecordKey,
    Option<serde_json::Value>,
    Option<serde_json::Value>,
)> {
    let SemanticChange::PropertyChanged {
        target,
        property,
        before: Some(SemanticValue::Text(before)),
        after: Some(SemanticValue::Text(after)),
    } = change
    else {
        return None;
    };
    if property.as_str() != "ui.authoring_record" || target.kind.as_str() != "ui.authoring_record" {
        return None;
    }
    let cell_semantics::SemanticIdentity::DocumentPath { document, path } = &target.identity else {
        return None;
    };
    if expected_asset.is_some_and(|asset| *document != asset.into_raw())
        || !path.as_str().starts_with("ui/authoring-records/")
    {
        return None;
    }
    let before: UiAuthoringRecordWitness = serde_json::from_str(before).ok()?;
    let after: UiAuthoringRecordWitness = serde_json::from_str(after).ok()?;
    let before_key = parse_ui_blueprint_definition_key(&before.path)?;
    let after_key = parse_ui_blueprint_definition_key(&after.path)?;
    if before_key != after_key {
        return None;
    }
    let into_opt = |record: UiAuthoringRecordValue| match record {
        UiAuthoringRecordValue::Missing => None,
        UiAuthoringRecordValue::Present { value } => Some(value),
    };
    Some((before_key, into_opt(before.record), into_opt(after.record)))
}

fn is_blueprint_semantic_kind(kind: &str) -> bool {
    kind.starts_with("blueprint.") || kind.starts_with("behavior.")
}

pub(in crate::project_controller) fn is_pure_blueprint_semantic_diff(
    diff: &cell_semantics::SemanticDiff,
) -> bool {
    !diff.changes.is_empty()
        && diff.changes.iter().all(|change| {
            if decode_ui_blueprint_record_change(None, change).is_some() {
                return true;
            }
            match change {
                cell_semantics::SemanticChange::NodeUpdated { before, after } => {
                    is_blueprint_semantic_kind(before.reference.kind.as_str())
                        && is_blueprint_semantic_kind(after.reference.kind.as_str())
                }
                cell_semantics::SemanticChange::NodeEnabledChanged { target, .. }
                | cell_semantics::SemanticChange::NodeRemoved { target }
                | cell_semantics::SemanticChange::PropertyChanged { target, .. } => {
                    is_blueprint_semantic_kind(target.kind.as_str())
                }
                cell_semantics::SemanticChange::NodeAdded { node } => {
                    is_blueprint_semantic_kind(node.reference.kind.as_str())
                }
                cell_semantics::SemanticChange::RelationAdded { relation }
                | cell_semantics::SemanticChange::RelationRemoved { relation } => {
                    is_blueprint_semantic_kind(relation.source.kind.as_str())
                        && is_blueprint_semantic_kind(relation.target.kind.as_str())
                }
            }
        })
}

pub(in crate::project_controller) fn is_pure_blueprint_semantic_diff_without_library_import(
    diff: &cell_semantics::SemanticDiff,
) -> bool {
    is_pure_blueprint_semantic_diff(diff)
        && diff.changes.iter().all(|change| {
            if let Some((key, _, _)) = decode_ui_blueprint_record_change(None, change) {
                !matches!(
                    key,
                    blueprint_editor::BlueprintDefinitionRecordKey::LibraryImport(_)
                )
            } else {
                !matches!(
                    change,
                    cell_semantics::SemanticChange::PropertyChanged { property, .. }
                        if property.as_str().contains("library_import")
                )
            }
        })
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
    let GraphTarget::Definition {
        graph: baseline_graph,
        ..
    } = baseline.graph;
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
                        "ui.authoring_record" => {
                            let (key, before_val, after_val) =
                                decode_ui_blueprint_record_change(Some(baseline.asset), change)?;
                            match key {
                                blueprint_editor::BlueprintDefinitionRecordKey::Presentation(
                                    target_graph,
                                    node,
                                ) => {
                                    if target_graph != baseline_graph {
                                        return None;
                                    }
                                    let before_pres = before_val
                                        .map(serde_json::from_value::<
                                            blueprint_editor::NodePresentation,
                                        >)
                                        .transpose()
                                        .ok()?;
                                    if baseline.document.presentation.nodes.get(&node)
                                        != before_pres.as_ref()
                                    {
                                        return None;
                                    }
                                    let after_pres = after_val
                                        .map(serde_json::from_value::<
                                            blueprint_editor::NodePresentation,
                                        >)
                                        .transpose()
                                        .ok()?;
                                    if graph.node_presentation_override(node) != after_pres.as_ref()
                                    {
                                        return None;
                                    }
                                    nodes.insert(node, after_pres.is_some());
                                }
                                blueprint_editor::BlueprintDefinitionRecordKey::Group(
                                    target_graph,
                                    group_id,
                                ) => {
                                    if target_graph != baseline_graph {
                                        return None;
                                    }
                                    let before_group: blueprint_editor::CollapsedGroup =
                                        serde_json::from_value(before_val?).ok()?;
                                    if baseline.document.presentation.groups.get(&group_id)
                                        != Some(&before_group)
                                    {
                                        return None;
                                    }
                                    let after_group: blueprint_editor::CollapsedGroup =
                                        serde_json::from_value(after_val?).ok()?;
                                    let mut geometry_only = before_group.clone();
                                    geometry_only.position = after_group.position;
                                    if geometry_only != after_group
                                        || graph.group(group_id) != Some(&after_group)
                                    {
                                        return None;
                                    }
                                    groups.insert(group_id);
                                }
                                _ => return None,
                            }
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
    if nodes.is_empty() && groups.is_empty() {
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
            } else if let Some((
                blueprint_editor::BlueprintDefinitionRecordKey::Node(target_graph, id),
                Some(before_val),
                Some(after_val),
            )) = decode_ui_blueprint_record_change(Some(baseline.asset), change)
            {
                let GraphTarget::Definition {
                    graph: baseline_graph,
                    ..
                } = baseline.graph;
                if target_graph != baseline_graph
                    || before_val.get("previous") != after_val.get("previous")
                    || before_val.get("next") != after_val.get("next")
                {
                    return None;
                }
                let Ok(before_node) = serde_json::from_value::<blueprint_editor::NodeData>(
                    before_val.get("value")?.clone(),
                ) else {
                    return None;
                };
                let Ok(after_node) = serde_json::from_value::<blueprint_editor::NodeData>(
                    after_val.get("value")?.clone(),
                ) else {
                    return None;
                };
                let Some(old) = baseline.document.node(id) else {
                    return None;
                };
                let Some(new) = graph.node(id) else {
                    return None;
                };
                if before_node.id != id
                    || after_node.id != id
                    || before_node.template != old.template
                    || after_node.template != old.template
                    || new.template != old.template
                    || before_node.pins != after_node.pins
                    || new.pins.len() != old.pin_count()
                    || new
                        .pins
                        .iter()
                        .enumerate()
                        .any(|(index, pin)| old.pin_id(index) != Some(*pin))
                    || before_node.dynamic_pins != after_node.dynamic_pins
                    || new.dynamic_pins != old.dynamic_pins
                    || before_node.format_text_arguments != after_node.format_text_arguments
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
                let mut changed_any = false;
                if before_node.title != after_node.title {
                    if before_node.title != old.title
                        || after_node.title != new.title
                        || patch
                            .title
                            .replace((before_node.title, after_node.title))
                            .is_some()
                    {
                        return None;
                    }
                    changed_any = true;
                }
                if before_node.enabled != after_node.enabled {
                    if matches!(
                        old.template,
                        blueprint_editor::NodeTemplate::FunctionEntry
                            | blueprint_editor::NodeTemplate::Return
                    ) || before_node.enabled != old.enabled
                        || after_node.enabled != new.enabled
                        || patch
                            .enabled
                            .replace((before_node.enabled, after_node.enabled))
                            .is_some()
                    {
                        return None;
                    }
                    changed_any = true;
                }
                if !property_image_matches(&before_node.property, &after_node.property) {
                    if !property_image_matches(&before_node.property, &old.property)
                        || !property_image_matches(&after_node.property, &new.property)
                        || !literal_property_keeps_binding_shape(
                            old.template,
                            &before_node.property,
                            &after_node.property,
                        )
                        || patch
                            .property
                            .replace((before_node.property, after_node.property))
                            .is_some()
                    {
                        return None;
                    }
                    changed_any = true;
                }
                if !changed_any {
                    return None;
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
