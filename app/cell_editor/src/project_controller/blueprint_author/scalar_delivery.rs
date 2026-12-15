//! 蓝图标量字段交付、别名/绑定形状证明以及移动/属性/元数据投影。

use super::*;

#[cfg(feature = "memory-authoring-test")]
pub(in crate::project_controller) fn session_blueprint_field_delivery(
    session: &dyn ProjectSessionPort,
    baseline: &BlueprintAuthorSnapshot,
    accepted: &cell_project::ProjectSessionEditResult,
) -> Result<Option<SessionBlueprintDelivery>, ProjectSessionPortError> {
    let mut baseline = baseline.clone();
    baseline.project_revision = accepted.published_revision;
    let prepared = match project_session_blueprint_fields(session, &baseline, accepted) {
        Ok(prepared) => prepared,
        Err(error) if error.code() == ProjectSessionErrorCode::Unsupported => None,
        Err(error) => return Err(error),
    };
    if let Some((receipt, lease)) = prepared {
        // Geometry needs the unique display-cache installer. Never clone a graph
        // here when a caller still holds an old immutable snapshot.
        if !receipt.nodes.is_empty() || !receipt.groups.is_empty() {
            return Ok(None);
        }
        baseline.document_revision = receipt.after.document_revision;
        baseline.project_revision = receipt.after.project_revision;
        baseline.edit_cursor = Some(lease.cursor());
        baseline.dirty = lease.dirty();
        return Ok(Some(SessionBlueprintDelivery {
            snapshot: Arc::new(baseline),
            incremental: true,
            root_lease: Some(lease),
            geometry_only: false,
        }));
    }
    Ok(
        project_scalar_receipt(&baseline, accepted).map(|snapshot| SessionBlueprintDelivery {
            snapshot,
            incremental: true,
            root_lease: None,
            geometry_only: false,
        }),
    )
}

#[cfg(feature = "memory-authoring-test")]
pub(in crate::project_controller) struct SessionBlueprintDelivery {
    pub snapshot: Arc<BlueprintAuthorSnapshot>,
    pub incremental: bool,
    pub root_lease: Option<cell_project::ProjectAuthorRootLease>,
    pub geometry_only: bool,
}

#[cfg(feature = "memory-authoring-test")]
pub(super) fn project_scalar_receipt(
    baseline: &BlueprintAuthorSnapshot,
    accepted: &cell_project::ProjectSessionEditResult,
) -> Option<Arc<BlueprintAuthorSnapshot>> {
    if baseline.edit_cursor != Some(accepted.from)
        || accepted.status != cell_project::ProjectSessionEditStatus::AcceptedInSession
        || accepted.published_revision != baseline.project_revision
    {
        return None;
    }
    if baseline.library_bindings.is_some()
        && !accepted.changes.iter().all(|change| match change {
            cell_project::ProjectChange::Semantic { asset, diff, .. }
                if *asset == baseline.asset =>
            {
                library_binding_graph_diff_proof(baseline, diff)
            }
            cell_project::ProjectChange::WorkingCopyChanged { asset, .. }
                if *asset == baseline.asset =>
            {
                true
            }
            _ => false,
        })
    {
        // A binding/slot/entity/component/declaration change needs a new complete
        // owner projection; it cannot inherit categories from the old body.
        return None;
    }
    let mut next = baseline.clone();
    let mut edits = 0usize;
    let mut author_revision = None;
    for change in &accepted.changes {
        let cell_project::ProjectChange::Semantic {
            asset,
            diff,
            before_author_revision,
            after_author_revision,
            ..
        } = change
        else {
            continue;
        };
        if *asset != baseline.asset || *before_author_revision != Some(baseline.document_revision) {
            return None;
        }
        author_revision = *after_author_revision;
        for change in &diff.changes {
            let SemanticChange::PropertyChanged {
                target,
                property,
                before: Some(SemanticValue::Text(before)),
                after: Some(SemanticValue::Text(after)),
            } = change
            else {
                continue;
            };
            if property.as_str() == "behavior.group_presentation" {
                #[derive(serde::Deserialize)]
                #[serde(deny_unknown_fields)]
                struct GroupImage {
                    id: blueprint_editor::PresentationId,
                    group: blueprint_editor::CollapsedGroup,
                }
                if target
                    != &blueprint_editor::graph_semantic_ref(
                        baseline.asset.into_raw(),
                        baseline.graph,
                    )
                {
                    return None;
                }
                let before: GroupImage = serde_json::from_str(before).ok()?;
                let after: GroupImage = serde_json::from_str(after).ok()?;
                let mut unchanged = before.group.clone();
                unchanged.position = after.group.position;
                if before.id != after.id
                    || unchanged != after.group
                    || after
                        .group
                        .position
                        .iter()
                        .any(|value| !value.is_finite() || value.abs() > 10_000_000.)
                    || next.document.presentation.groups.get(&before.id) != Some(&before.group)
                {
                    return None;
                }
                Arc::make_mut(&mut next.document)
                    .presentation
                    .groups
                    .insert(after.id, after.group.clone());
                if let Some(definition) = next.author_definition.as_mut() {
                    let blueprint_editor::GraphTarget::Definition {
                        definition: definition_id,
                        graph: graph_id,
                    } = baseline.graph;
                    let definition = Arc::make_mut(definition);
                    if definition.id != definition_id {
                        return None;
                    }
                    let graph = definition
                        .graphs
                        .iter_mut()
                        .find(|graph| graph.id == graph_id)?;
                    if graph.data.presentation.groups.get(&before.id) != Some(&before.group) {
                        return None;
                    }
                    graph.data.presentation.groups.insert(after.id, after.group);
                }
                edits += 1;
                continue;
            }
            if matches!(
                property.as_str(),
                "behavior.variable_name" | "behavior.variable_default" | "behavior.interface_name"
            ) {
                let cell_semantics::SemanticIdentity::DocumentPath { document, path } =
                    &target.identity
                else {
                    return None;
                };
                if *document != baseline.asset.into_raw() {
                    return None;
                }
                let parts = path.as_str().split('/').collect::<Vec<_>>();
                let ["behavior", definition, collection, id] = parts.as_slice() else {
                    return None;
                };
                let definition_id = definition.parse::<blueprint_editor::DefinitionId>().ok()?;
                let definition = Arc::make_mut(next.author_definition.as_mut()?);
                if definition.id != definition_id {
                    return None;
                }
                match (property.as_str(), *collection) {
                    ("behavior.variable_name" | "behavior.variable_default", "variables") => {
                        let id = id.parse::<blueprint_editor::VariableId>().ok()?;
                        if blueprint_editor::behavior::member_ref(
                            *document,
                            definition_id,
                            "variables",
                            id,
                        ) != *target
                        {
                            return None;
                        }
                        let variable = definition.variables.iter_mut().find(|v| v.id == id)?;
                        if property.as_str() == "behavior.variable_name" {
                            let old: String = serde_json::from_str(before).ok()?;
                            if variable.name != old {
                                return None;
                            }
                            variable.name = serde_json::from_str(after).ok()?;
                        } else {
                            let old: blueprint_editor::AuthorValue =
                                serde_json::from_str(before).ok()?;
                            if variable.default != old {
                                return None;
                            }
                            variable.default = serde_json::from_str(after).ok()?;
                        }
                    }
                    ("behavior.interface_name", "interfaces") => {
                        let id = id.parse::<blueprint_editor::ExportId>().ok()?;
                        if blueprint_editor::behavior::member_ref(
                            *document,
                            definition_id,
                            "interfaces",
                            id,
                        ) != *target
                        {
                            return None;
                        }
                        let interface = definition.interfaces.iter_mut().find(|i| i.id == id)?;
                        let old: String = serde_json::from_str(before).ok()?;
                        if interface.name != old {
                            return None;
                        }
                        interface.name = serde_json::from_str(after).ok()?;
                    }
                    _ => return None,
                }
                edits += 1;
                continue;
            }
            if !property.as_str().starts_with("behavior.node_") {
                continue;
            }
            let (owner, graph, node_id) = blueprint_editor::parse_node_target(target)?;
            if owner != baseline.asset.into_raw() || graph != baseline.graph {
                return None;
            }
            let editor = Arc::make_mut(&mut next.document);
            let node = editor.node_mut(node_id)?;
            match property.as_str() {
                "behavior.node_title" => {
                    let old: String = serde_json::from_str(before).ok()?;
                    if node.title != old {
                        return None;
                    }
                    node.title = serde_json::from_str(after).ok()?;
                }
                "behavior.node_enabled" => {
                    let old: bool = serde_json::from_str(before).ok()?;
                    if node.enabled != old {
                        return None;
                    }
                    node.enabled = serde_json::from_str(after).ok()?;
                }
                "behavior.node_property" => {
                    let old: blueprint_editor::NodeProperty = serde_json::from_str(before).ok()?;
                    if node.property != old {
                        return None;
                    }
                    node.property = serde_json::from_str(after).ok()?;
                }
                "behavior.node_presentation" => {
                    let old: Option<blueprint_editor::NodePresentation> =
                        serde_json::from_str(before).ok()?;
                    if editor.presentation.nodes.get(&node_id) != old.as_ref() {
                        return None;
                    }
                    let new: Option<blueprint_editor::NodePresentation> =
                        serde_json::from_str(after).ok()?;
                    let layout = new.clone().unwrap_or_else(|| {
                        blueprint_editor::NodePresentation::for_node(
                            &blueprint_editor::NodeData::from(editor.node(node_id).unwrap()),
                            [0., 0.],
                        )
                    });
                    let node = editor.node_mut(node_id)?;
                    node.position = math::Vec2::new(layout.position[0], layout.position[1]);
                    node.size = math::Vec2::new(layout.size[0], layout.size[1]);
                    if let Some(new) = new {
                        editor.presentation.nodes.insert(node_id, new);
                    } else {
                        editor.presentation.nodes.remove(&node_id);
                    }
                }
                _ => return None,
            }
            let definition = Arc::make_mut(next.author_definition.as_mut()?);
            let blueprint_editor::GraphTarget::Definition { graph, .. } = baseline.graph;
            let graph = definition.graphs.iter_mut().find(|g| g.id == graph)?;
            *graph.data.nodes.iter_mut().find(|n| n.id == node_id)? =
                blueprint_editor::NodeData::from(editor.node(node_id)?);
            if let Some(layout) = editor.presentation.nodes.get(&node_id) {
                graph
                    .data
                    .presentation
                    .nodes
                    .insert(node_id, layout.clone());
            } else {
                graph.data.presentation.nodes.remove(&node_id);
            }
            edits += 1;
        }
    }
    if edits == 0 {
        return None;
    }
    next.document_revision = author_revision?;
    next.edit_cursor = Some(accepted.to);
    next.dirty = accepted
        .changes
        .iter()
        .rev()
        .find_map(|change| match change {
            cell_project::ProjectChange::WorkingCopyChanged { asset, dirty }
                if *asset == baseline.asset =>
            {
                Some(*dirty)
            }
            _ => None,
        })?;
    if let Some(bindings) = &next.library_bindings {
        bindings.validate(next.author_definition.as_deref()?).ok()?;
    }
    Some(Arc::new(next))
}

/// A complete Diff can carry the frozen object category projection forward
/// only when every persistent change is a scalar on this graph. The attachment
/// record proof checks the entire shell, including slot.targets, requirements,
/// binding kinds and library/import identities, with only graph data replaced.
pub(super) fn library_binding_graph_diff_proof(
    baseline: &BlueprintAuthorSnapshot,
    diff: &cell_semantics::SemanticDiff,
) -> bool {
    let Some((graph_diff, _)) = graph_attachment_receipt(baseline, diff) else {
        return false;
    };
    graph_diff.changes.iter().all(|change| {
        if let SemanticChange::NodeEnabledChanged {
            target,
            before,
            after,
        } = change
        {
            return enabled_state_alias_proof(baseline, &graph_diff, target, *before, *after);
        }
        let SemanticChange::PropertyChanged {
            target,
            property,
            before: Some(before_value),
            after: Some(after_value),
        } = change
        else {
            return false;
        };
        if property.as_str() == "blueprint.value" {
            return literal_value_alias_proof(
                baseline,
                &graph_diff,
                target,
                before_value,
                after_value,
            );
        }
        if property.as_str() == "blueprint.enabled" {
            let (SemanticValue::Bool(before), SemanticValue::Bool(after)) =
                (before_value, after_value)
            else {
                return false;
            };
            return graph_diff
                .changes
                .iter()
                .filter(|change| {
                    matches!(change,
                        SemanticChange::PropertyChanged { target: candidate, property, .. }
                            if candidate == target && property.as_str() == "blueprint.enabled"
                    )
                })
                .count()
                == 1
                && enabled_state_alias_proof(baseline, &graph_diff, target, *before, *after);
        }
        let (SemanticValue::Text(before), SemanticValue::Text(after)) = (before_value, after_value)
        else {
            return false;
        };
        let Some((owner, graph, node)) = blueprint_editor::parse_node_target(target) else {
            return false;
        };
        if owner != baseline.asset.into_raw()
            || graph != baseline.graph
            || baseline.document.node(node).is_none()
        {
            return false;
        }
        match property.as_str() {
            "behavior.node_title" | "behavior.node_enabled" | "behavior.node_presentation" => true,
            "behavior.node_property" => {
                let (Ok(before), Ok(after)) = (
                    serde_json::from_str::<blueprint_editor::NodeProperty>(before),
                    serde_json::from_str::<blueprint_editor::NodeProperty>(after),
                ) else {
                    return false;
                };
                let Some(stored) = baseline.document.node(node) else {
                    return false;
                };
                if stored.property != before {
                    return false;
                }
                match (&before, &after) {
                    (
                        blueprint_editor::NodeProperty::LibraryCall(before),
                        blueprint_editor::NodeProperty::LibraryCall(after),
                    ) => before.import == after.import && before.function_id == after.function_id,
                    _ => literal_property_keeps_binding_shape(stored.template, &before, &after),
                }
            }
            _ => false,
        }
    })
}
/// The generic semantic value is a mirror of the authoritative typed property,
/// not another edit to ignore. Require exactly one matching canonical field and
/// derive both mirror values with the domain's existing semantic projection.
pub(super) fn enabled_state_alias_proof(
    baseline: &BlueprintAuthorSnapshot,
    diff: &cell_semantics::SemanticDiff,
    target: &cell_semantics::SemanticRef,
    before: bool,
    after: bool,
) -> bool {
    let (owner, graph, id, pin) =
        if let Some((owner, graph, id)) = blueprint_editor::parse_node_target(target) {
            (owner, graph, id, None)
        } else if let Some((owner, graph, id, pin)) = blueprint_editor::parse_pin_target(target) {
            (owner, graph, id, Some(pin))
        } else {
            return false;
        };
    let Some(stored) = baseline.document.node(id) else {
        return false;
    };
    if owner != baseline.asset.into_raw() || graph != baseline.graph || stored.enabled != before
        || before == after || pin.is_some_and(|pin| stored.pin_index(pin).is_none())
        || diff.changes.iter().filter(|change| matches!(change, SemanticChange::NodeEnabledChanged { target: candidate, .. } if candidate == target)).count() != 1
    { return false; }
    let canonical = blueprint_editor::node_semantic_ref(owner, graph, id);
    let mut records = diff.changes.iter().filter_map(|change| match change {
        SemanticChange::PropertyChanged {
            target,
            property,
            before: Some(SemanticValue::Text(a)),
            after: Some(SemanticValue::Text(b)),
        } if *target == canonical && property.as_str() == "behavior.node_enabled" => Some((a, b)),
        _ => None,
    });
    let Some((a, b)) = records.next() else {
        return false;
    };
    records.next().is_none()
        && serde_json::from_str::<bool>(a).ok() == Some(before)
        && serde_json::from_str::<bool>(b).ok() == Some(after)
}

pub(super) fn literal_value_alias_proof(
    baseline: &BlueprintAuthorSnapshot,
    diff: &cell_semantics::SemanticDiff,
    target: &cell_semantics::SemanticRef,
    before_value: &SemanticValue,
    after_value: &SemanticValue,
) -> bool {
    let Some((owner, graph, node)) = blueprint_editor::parse_node_target(target) else {
        return false;
    };
    if owner != baseline.asset.into_raw() || graph != baseline.graph {
        return false;
    }
    let Some(stored) = baseline.document.node(node) else {
        return false;
    };
    let mut properties = diff.changes.iter().filter_map(|change| match change {
        SemanticChange::PropertyChanged {
            target: candidate,
            property,
            before: Some(SemanticValue::Text(before)),
            after: Some(SemanticValue::Text(after)),
        } if candidate == target && property.as_str() == "behavior.node_property" => {
            Some((before, after))
        }
        _ => None,
    });
    let Some((before, after)) = properties.next() else {
        return false;
    };
    if properties.next().is_some() {
        return false;
    }
    let (Ok(before), Ok(after)) = (
        serde_json::from_str::<blueprint_editor::NodeProperty>(before),
        serde_json::from_str::<blueprint_editor::NodeProperty>(after),
    ) else {
        return false;
    };
    stored.property == before
        && literal_property_keeps_binding_shape(stored.template, &before, &after)
        && blueprint_editor::BlueprintSemanticAdapter::property_semantic_value(&before)
            == *before_value
        && blueprint_editor::BlueprintSemanticAdapter::property_semantic_value(&after)
            == *after_value
}
/// These literal templates have fixed pin types and no Binding/Variable/resource
/// identity. Keep the whole attachment-shell proof above and the canonical scalar
/// receipt replay below; same enum variant alone is not sufficient (FormatText,
/// Object and all declaration/call properties still require a complete image).
pub(super) fn literal_property_keeps_binding_shape(
    template: blueprint_editor::NodeTemplate,
    before: &blueprint_editor::NodeProperty,
    after: &blueprint_editor::NodeProperty,
) -> bool {
    use blueprint_editor::{NodeProperty as P, NodeTemplate as T};
    match (template, before, after) {
        (T::Float, P::Float(a), P::Float(b)) => a.is_finite() && b.is_finite(),
        (T::Integer, P::Integer(_), P::Integer(_)) | (T::Boolean, P::Boolean(_), P::Boolean(_)) => {
            true
        }
        (T::String | T::Text | T::Name, P::Text(_), P::Text(_)) => true,
        (T::Color, P::Color(a), P::Color(b)) => a.iter().chain(b).all(|value| value.is_finite()),
        (T::Vector, P::Vector(a), P::Vector(b)) => a.iter().chain(b).all(|value| value.is_finite()),
        (T::PrintString, P::PrintString(a), P::PrintString(b)) => {
            [a, b].into_iter().all(|settings| {
                settings.color.has_valid_rgba()
                    && ::blueprint::checked_duration(settings.duration).is_ok()
            })
        }
        _ => false,
    }
}
pub(super) async fn read_blueprint_delivery(
    session: &dyn ProjectSessionPort,
    key: (ProjectId, AssetId, u64, Option<GraphTarget>),
    projection: BrowserProjection,
) -> Result<BlueprintEditDelivery, ProjectSessionPortError> {
    let snapshot = read_blueprint_snapshot(session, key, false).await?;
    let explorer = session.current_explorer_snapshot()?;
    if explorer.project_id != key.0 || explorer.generation != key.2 {
        return Err(blueprint_failure(
            ProjectSessionErrorCode::RevisionConflict,
            "project changed before Blueprint presentation delivery",
        ));
    }
    let metadata = document_metadata_from_snapshot(&explorer);
    let browser = if projection == BrowserProjection::Full {
        explorer
    } else {
        snapshot_from_session_projection(session, &projection)?
    };
    if browser.project_id != key.0 || browser.generation != key.2 {
        return Err(blueprint_failure(
            ProjectSessionErrorCode::RevisionConflict,
            "project changed during Blueprint presentation delivery",
        ));
    }
    let model = model_from_project_snapshot(session, &browser)
        .map_err(|e| blueprint_failure(ProjectSessionErrorCode::Internal, e))?;
    Ok(BlueprintEditDelivery::Full {
        snapshot,
        model,
        metadata,
        projection,
    })
}

pub(super) fn blueprint_name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("static Blueprint name")
}
pub(super) fn blueprint_failure(
    code: ProjectSessionErrorCode,
    message: impl Into<String>,
) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "Blueprint author", message)
}
/// BP4 adds a complete attachment record to the authoritative diff. Verify
/// that its only persistent difference is this graph, then keep the existing
/// strict graph/property replay comparison. No author read or partial acceptance.
pub(super) fn graph_attachment_receipt(
    baseline: &BlueprintAuthorSnapshot,
    confirmed: &cell_semantics::SemanticDiff,
) -> Option<(
    cell_semantics::SemanticDiff,
    Option<blueprint_editor::BlueprintDefinition>,
)> {
    let mut graph_diff = confirmed.clone();
    let mut after_definition = None;
    for change in &confirmed.changes {
        let SemanticChange::PropertyChanged {
            target,
            property,
            before: Some(SemanticValue::Text(before)),
            after: Some(SemanticValue::Text(after)),
        } = change
        else {
            continue;
        };
        if property.as_str() != "behavior.attachment_record" {
            continue;
        }
        if after_definition.is_some() {
            return None;
        }
        let slot = baseline.attachment_slot?;
        if *target
            != blueprint_editor::attachment_authoring::attachment_ref(
                baseline.asset.into_raw(),
                slot,
            )
        {
            return None;
        }
        let before_value: serde_json::Value = serde_json::from_str(before).ok()?;
        let after_value: serde_json::Value = serde_json::from_str(after).ok()?;
        if before_value["slot_id"].as_str() != Some(slot.to_string().as_str())
            || before_value["source"]["kind"] != "inline"
        {
            return None;
        }
        let before_def: blueprint_editor::BlueprintDefinition =
            serde_json::from_value(before_value["source"]["definition"].clone()).ok()?;
        let after_def: blueprint_editor::BlueprintDefinition =
            serde_json::from_value(after_value["source"]["definition"].clone()).ok()?;
        let cached = baseline.author_definition.as_ref()?;
        let exact_before = serde_json::to_string(&before_def).ok()?;
        if serde_json::to_string(cached.as_ref()).ok()? != exact_before {
            // The declaration source can have an older layout after a proved geometry-only
            // change. Reconstruct the complete current attachment solely for this full
            // record check; no ordinary position-field update takes this path.
            let current = project_definition_metadata(baseline, &baseline.document)??;
            if serde_json::to_string(current.as_ref()).ok()? != exact_before {
                return None;
            }
        }
        let GraphTarget::Definition { definition, graph } = baseline.graph;
        if before_def.id != definition || after_def.id != definition {
            return None;
        }
        after_def.validate(Default::default()).ok()?;
        let mut without_graph = after_def.clone();
        without_graph
            .graphs
            .iter_mut()
            .find(|g| g.id == graph)?
            .data = before_def.graph(graph)?.clone();
        if serde_json::to_string(&without_graph).ok()? != serde_json::to_string(&before_def).ok()? {
            return None;
        }
        let mut expected = before_value;
        expected["source"]["definition"] = serde_json::to_value(&after_def).ok()?;
        if serde_json::to_string(&expected).ok()? != serde_json::to_string(&after_value).ok()? {
            return None;
        }
        after_definition = Some(after_def);
    }
    graph_diff.changes.retain(|change|!matches!(change,SemanticChange::PropertyChanged{property,..} if property.as_str()=="behavior.attachment_record"));
    Some((graph_diff, after_definition))
}
pub(super) fn attachment_receipt_matches(
    baseline: &BlueprintAuthorSnapshot,
    document: &BlueprintEditor,
    expected: Option<&blueprint_editor::BlueprintDefinition>,
) -> bool {
    let Some(expected) = expected else {
        return true;
    };
    project_definition_metadata(baseline, document)
        .and_then(|d| d)
        .is_some_and(|actual| {
            serde_json::to_string(actual.as_ref()).ok() == serde_json::to_string(expected).ok()
        })
}
/// Reconcile only a confirmed position change. All other project changes still
/// use the authoritative full read. The Project result, not the GUI action, is
/// the source of both the values and author/project revisions.
pub(super) fn project_moved_blueprint(
    baseline: &BlueprintAuthorSnapshot,
    result: &cell_project::ProjectCommandResult,
) -> Option<Arc<BlueprintAuthorSnapshot>> {
    let [
        cell_project::ProjectChange::Semantic {
            asset,
            diff,
            before_author_revision: Some(before_author),
            after_author_revision: Some(after_author),
        },
        cell_project::ProjectChange::WorkingCopyChanged {
            asset: dirty_asset,
            dirty: true,
        },
    ] = result.diff.changes.as_slice()
    else {
        return None;
    };
    if result.status != ProjectCommandStatus::Applied
        || *asset != baseline.asset
        || *dirty_asset != baseline.asset
        || result.diff.from_revision != baseline.project_revision
        || result.diff.to_revision != result.revision
        || *before_author != baseline.document_revision
        || before_author.checked_add(1) != Some(*after_author)
        || diff.changes.is_empty()
    {
        return None;
    }
    if baseline.library_bindings.is_some() && !library_binding_graph_diff_proof(baseline, diff) {
        return None;
    }
    let (graph_diff, attachment_definition) = graph_attachment_receipt(baseline, diff)?;
    let diff = &graph_diff;
    #[derive(Default, PartialEq)]
    struct Coordinates {
        x: Option<(f32, f32)>,
        y: Option<(f32, f32)>,
    }
    let mut coordinates = BTreeMap::<NodeId, Coordinates>::new();
    let mut graph_record = None;
    for change in &diff.changes {
        if let SemanticChange::PropertyChanged {
            target,
            property,
            before: Some(SemanticValue::Text(before)),
            after: Some(SemanticValue::Text(after)),
        } = change
            && property.as_str() == "behavior.graph_record"
        {
            if *target
                != blueprint_editor::graph_semantic_ref(baseline.asset.into_raw(), baseline.graph)
                || graph_record.replace((before, after)).is_some()
            {
                return None;
            }
            continue;
        }
        let SemanticChange::PropertyChanged {
            target,
            property,
            before: Some(SemanticValue::Number(before)),
            after: Some(SemanticValue::Number(after)),
        } = change
        else {
            return None;
        };
        let path = match &target.identity {
            cell_semantics::SemanticIdentity::DocumentPath { document, path }
                if *document == baseline.asset.into_raw()
                    && target.kind.as_str() == "blueprint.node" =>
            {
                path.as_str()
            }
            _ => return None,
        };
        let id = path
            .strip_prefix(&format!("{}/{}/", baseline.graph.graph_path(), "nodes"))?
            .parse::<NodeId>()
            .ok()?;
        if target
            != &blueprint_ref(
                baseline.asset,
                "blueprint.node",
                baseline.graph.node_path(id),
            )
        {
            return None;
        }
        let old = *before as f32;
        let new = *after as f32;
        if !before.is_finite()
            || !after.is_finite()
            || f64::from(old) != *before
            || f64::from(new) != *after
        {
            return None;
        }
        let entry = coordinates.entry(id).or_default();
        match property.as_str() {
            "blueprint.position_x" if entry.x.replace((old, new)).is_none() => {}
            "blueprint.position_y" if entry.y.replace((old, new)).is_none() => {}
            _ => return None,
        }
    }
    if let Some((before_record, after_record)) = graph_record {
        let before_data = baseline.document.to_graph_data().ok()?;
        if serde_json::to_string(&before_data).ok()? != *before_record {
            return None;
        }
        let after_data: blueprint_editor::GraphData = serde_json::from_str(after_record).ok()?;
        after_data.validate(Default::default()).ok()?;
        if after_data.nodes.len() != before_data.nodes.len() {
            return None;
        }
        let mut only_positions = after_data.clone();
        let mut expected = BTreeMap::new();
        for (old, new) in before_data.nodes.iter().zip(&after_data.nodes) {
            if old.id != new.id {
                return None;
            }
            let old_layout = before_data.node_presentation(old);
            let new_layout = after_data.node_presentation(new);
            if old_layout.size != new_layout.size {
                return None;
            }
            if let Some(original) = before_data.presentation.nodes.get(&old.id) {
                only_positions.presentation.nodes.get_mut(&old.id)?.position = original.position;
            } else if old_layout.position != new_layout.position {
                only_positions.presentation.nodes.remove(&old.id);
            }
            let mut axes = Coordinates::default();
            if old_layout.position[0] != new_layout.position[0] {
                axes.x = Some((old_layout.position[0], new_layout.position[0]));
            }
            if old_layout.position[1] != new_layout.position[1] {
                axes.y = Some((old_layout.position[1], new_layout.position[1]));
            }
            if axes.x.is_some() || axes.y.is_some() {
                expected.insert(old.id, axes);
            }
        }
        // Exact serialized comparison preserves signed zeros and ordered author fields.
        // Every non-position change must use the full owning-document read path.
        if serde_json::to_string(&only_positions).ok()? != *before_record || expected != coordinates
        {
            return None;
        }
        let document = BlueprintEditor::from_graph_data(&after_data).ok()?;
        if !attachment_receipt_matches(baseline, &document, attachment_definition.as_ref()) {
            return None;
        }
        return Some(Arc::new(BlueprintAuthorSnapshot {
            effect_targets: baseline.effect_targets.clone(),
            spatial_local_choices: baseline.spatial_local_choices.clone(),
            attachment_slot: baseline.attachment_slot,
            author_definition: baseline.author_definition.clone(),
            document: Arc::new(document),
            project_revision: result.revision,
            document_revision: *after_author,
            dirty: true,
            ..baseline.clone()
        }));
    }
    // Check every changed target against the displayed author before cloning.
    for (id, change) in &coordinates {
        let node = baseline.document.node(*id)?;
        if change.x.is_some_and(|(old, _)| node.position.x != old)
            || change.y.is_some_and(|(old, _)| node.position.y != old)
        {
            return None;
        }
    }
    let mut document = (*baseline.document).clone();
    for (id, change) in coordinates {
        let node = document.node_mut(id)?;
        if let Some((_, x)) = change.x {
            node.position.x = x;
        }
        if let Some((_, y)) = change.y {
            node.position.y = y;
        }
    }
    if !attachment_receipt_matches(baseline, &document, attachment_definition.as_ref()) {
        return None;
    }
    Some(Arc::new(BlueprintAuthorSnapshot {
        graph: baseline.graph,
        project: baseline.project,
        asset: baseline.asset,
        project_revision: result.revision,
        document_revision: *after_author,
        effect_targets: baseline.effect_targets.clone(),
        spatial_local_choices: baseline.spatial_local_choices.clone(),
        attachment_slot: baseline.attachment_slot,
        author_definition: baseline.author_definition.clone(),
        library_bindings: baseline.library_bindings.clone(),
        document: Arc::new(document),
        dirty: true,
        #[cfg(feature = "memory-authoring-test")]
        edit_cursor: baseline.edit_cursor,
    }))
}

pub(super) fn project_definition_metadata(
    baseline: &BlueprintAuthorSnapshot,
    editor: &BlueprintEditor,
) -> Option<Option<Arc<blueprint_editor::BlueprintDefinition>>> {
    let Some(definition) = baseline.author_definition.as_ref() else {
        return Some(None);
    };
    let GraphTarget::Definition {
        definition: id,
        graph,
    } = baseline.graph;
    if definition.id != id {
        return None;
    }
    let mut projected = definition.clone();
    let record = Arc::make_mut(&mut projected)
        .graphs
        .iter_mut()
        .find(|record| record.id == graph)?;
    record.data = editor.to_graph_data().ok()?;
    projected.validate(Default::default()).ok()?;
    Some(Some(projected))
}

pub(super) fn project_property_blueprint(
    baseline: &BlueprintAuthorSnapshot,
    request: &SemanticActionRequest,
    result: &cell_project::ProjectCommandResult,
) -> Option<Arc<BlueprintAuthorSnapshot>> {
    let [
        cell_project::ProjectChange::Semantic {
            asset,
            diff,
            before_author_revision: Some(before_author),
            after_author_revision: Some(after_author),
        },
        cell_project::ProjectChange::WorkingCopyChanged {
            asset: dirty_asset,
            dirty: true,
        },
    ] = result.diff.changes.as_slice()
    else {
        return None;
    };
    if result.status != ProjectCommandStatus::Applied
        || *asset != baseline.asset
        || *dirty_asset != baseline.asset
        || result.diff.from_revision != baseline.project_revision
        || result.diff.to_revision != result.revision
        || *before_author != baseline.document_revision
        || before_author.checked_add(1) != Some(*after_author)
    {
        return None;
    }
    if baseline.library_bindings.is_some() && !library_binding_graph_diff_proof(baseline, diff) {
        return None;
    }
    let (graph_diff, attachment_definition) = graph_attachment_receipt(baseline, diff)?;
    let document = BlueprintProjectAdapter::new()
        .replay_confirmed_property_for_graph_with_libraries(
            *asset,
            baseline.graph,
            *before_author,
            &baseline.document,
            &baseline.author_definition.as_ref()?.library_imports,
            request,
            &graph_diff,
        )?;
    if !attachment_receipt_matches(baseline, &document, attachment_definition.as_ref()) {
        return None;
    }
    Some(Arc::new(BlueprintAuthorSnapshot {
        graph: baseline.graph,
        project: baseline.project,
        asset: baseline.asset,
        project_revision: result.revision,
        document_revision: *after_author,
        effect_targets: baseline.effect_targets.clone(),
        spatial_local_choices: baseline.spatial_local_choices.clone(),
        attachment_slot: baseline.attachment_slot,
        author_definition: project_definition_metadata(baseline, &document)?,
        library_bindings: baseline.library_bindings.clone(),
        document: Arc::new(document),
        dirty: true,
        #[cfg(feature = "memory-authoring-test")]
        edit_cursor: baseline.edit_cursor,
    }))
}
