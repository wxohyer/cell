//! UI 布局语义动作应用、控件 ID 分配、默认命名与属性批量编辑解析。

use super::*;

pub(in super::super::super) fn apply(
    adapter: &UiProjectAdapter,
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    request: &SemanticActionRequest,
) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
    apply_with_sources(adapter, asset, bytes, revision, request, None)
}
pub(in super::super::super) fn apply_with_sources(
    adapter: &UiProjectAdapter,
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    request: &SemanticActionRequest,
    sources: Option<&cell_project::ProjectDomainDescriptors>,
) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
    apply_with_allocation(adapter, asset, bytes, revision, request, sources, None)
}

pub(in super::super::super) fn apply_with_allocation(
    adapter: &UiProjectAdapter,
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    request: &SemanticActionRequest,
    sources: Option<&cell_project::ProjectDomainDescriptors>,
    allocation: Option<cell_id::CellId>,
) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
    if request.expected_revision != Some(revision) {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::RevisionConflict,
            "current UI writes require the current expected_revision",
        ));
    }
    if request.dry_run {
        return Err(invalid(
            "semantic dry-run must use ProjectCommandRequest.dry_run",
        ));
    }
    let mut document = adapter.decode_layout(bytes)?;
    let structure_before =
        crate::owning_working::needs_structure_record(request.operation.as_str())
            .then(|| adapter.encode_layout(&document))
            .transpose()?;
    validate_ref(asset, &document, &request.target)?;
    let property_edits = if request.operation.as_str() == "ui.properties_set" {
        Some(parse_property_edits(asset, &document, request)?)
    } else {
        None
    };
    let mut pending: Vec<_> = if property_edits.is_some()
        || request.operation.as_str().starts_with("ui.resource_")
        || request.operation.as_str().starts_with("ui.constructor_")
        || request.operation.as_str().starts_with("ui.public_slot_")
        || request.operation.as_str().starts_with("ui.slot_content_")
    {
        Vec::new()
    } else {
        request.arguments.values().collect()
    };
    while let Some(value) = pending.pop() {
        match value {
            SemanticValue::Reference(r) => validate_ref(asset, &document, r)?,
            SemanticValue::List(v) => pending.extend(v),
            SemanticValue::Object(v) => pending.extend(v.values()),
            _ => {}
        }
    }
    let before = snapshot(asset, revision, &document)?;
    let registry = cell_ui_eui::author_registry();
    let budget = LayoutBudget::default();
    let target = target_widget(request)?;
    match request.operation.as_str() {
        "ui.plot_curve_set" => {
            let curve: cell_ui::plot::PlotCurveBinding =
                serde_json::from_value(semantic_json(argument(request, "ui.curve")?)?)
                    .map_err(adapter_error)?;
            if curve.target != target {
                return Err(invalid(
                    "Plot curve target differs from the complete request target",
                ));
            }
            if document
                .plot_curves
                .iter()
                .any(|old| old.id == curve.id && old.target != target)
            {
                return Err(invalid("series identity already belongs to another Plot"));
            }
            if let Some(old) = document
                .plot_curves
                .iter_mut()
                .find(|old| old.id == curve.id)
            {
                *old = curve;
            } else {
                document.plot_curves.push(curve);
            }
        }
        "ui.plot_curve_remove" => {
            let SemanticValue::Text(id) = argument(request, "ui.series")? else {
                return Err(invalid("ui.series requires a typed series ID"));
            };
            let id: cell_ui::plot::PlotSeriesId = id.parse().map_err(adapter_error)?;
            let index = document
                .plot_curves
                .iter()
                .position(|curve| curve.id == id && curve.target == target)
                .ok_or_else(|| invalid("Plot series does not belong to the target"))?;
            document.plot_curves.remove(index);
        }
        "ui.property_binding_set" => {
            let binding: cell_ui::binding::UiPropertyBinding =
                serde_json::from_value(semantic_json(argument(request, "ui.binding")?)?)
                    .map_err(adapter_error)?;
            if binding.target != target {
                return Err(invalid(
                    "UI property binding target differs from the complete request target",
                ));
            }
            if document
                .property_bindings
                .iter()
                .any(|old| old.id == binding.id && old.target != target)
            {
                return Err(invalid(
                    "UI property binding identity already belongs to another widget",
                ));
            }
            if let Some(old) = document.property_bindings.iter_mut().find(|old| {
                old.id == binding.id
                    || (old.target == binding.target && old.property == binding.property)
            }) {
                *old = binding;
            } else {
                document.property_bindings.push(binding);
            }
            cell_ui::binding::validate_property_bindings(
                &document.property_bindings,
                &document.nodes,
            )
            .map_err(invalid)?;
        }
        "ui.property_binding_remove" => {
            let SemanticValue::Text(id_or_prop) = argument(request, "ui.binding")? else {
                return Err(invalid(
                    "ui.binding requires a typed binding ID or bindable property name",
                ));
            };
            let pos = if let Ok(id) = id_or_prop.parse::<cell_ui::binding::UiPropertyBindingId>() {
                document
                    .property_bindings
                    .iter()
                    .position(|b| b.id == id && b.target == target)
            } else if let Some(prop) = cell_ui::binding::UiBindableProperty::parse(id_or_prop) {
                document
                    .property_bindings
                    .iter()
                    .position(|b| b.property == prop && b.target == target)
            } else {
                None
            };
            let index = pos.ok_or_else(|| {
                invalid("UI property binding does not belong to the target")
            })?;
            document.property_bindings.remove(index);
        }
        "ui.resource_instance_create"
        | "ui.resource_instance_rebind"
        | "ui.constructor_property_set"
        | "ui.public_slot_declare"
        | "ui.public_slot_remove"
        | "ui.slot_content_attach"
        | "ui.slot_content_detach" => {
            apply_resource_request(
                adapter,
                asset,
                &mut document,
                request,
                &registry,
                budget,
                sources,
            )?;
        }
        "ui.layout_set" => {
            let edits = match request.arguments.get(&name("ui.edits")) {
                None => vec![(target, argument_slot(request)?)],
                Some(SemanticValue::List(values))
                    if !request.arguments.contains_key(&name("ui.slot")) =>
                {
                    values
                        .iter()
                        .map(|value| {
                            let SemanticValue::Object(fields) = value else {
                                return Err(invalid("ui.edits entries must be objects"));
                            };
                            if fields.len() != 2 {
                                return Err(invalid(
                                    "each edit requires exactly ui.node and ui.slot",
                                ));
                            }
                            let Some(SemanticValue::Reference(reference)) =
                                fields.get(&name("ui.node"))
                            else {
                                return Err(invalid("edit requires ui.node reference"));
                            };
                            let slot = fields
                                .get(&name("ui.slot"))
                                .ok_or_else(|| invalid("edit requires ui.slot"))?;
                            Ok((
                                reference_widget(reference)?,
                                serde_json::from_value(semantic_json(slot)?)
                                    .map_err(adapter_error)?,
                            ))
                        })
                        .collect::<Result<Vec<_>, ProjectCommandError>>()?
                }
                _ => {
                    return Err(invalid(
                        "ui.edits must be a list and is exclusive with ui.slot",
                    ));
                }
            };
            document
                .set_layouts(edits, &registry, budget)
                .map_err(adapter_error)?;
        }
        "ui.widget_create" | "ui.widget_replace_content" => {
            let replacing = request.operation.as_str() == "ui.widget_replace_content";
            if replacing
                && (request
                    .arguments
                    .keys()
                    .any(|key| !matches!(key.as_str(), "ui.widget_kind" | "ui.name"))
                    || request
                        .arguments
                        .get(&name("ui.name"))
                        .is_some_and(|value| !matches!(value, SemanticValue::Text(_))))
            {
                return Err(invalid(
                    "content replacement accepts only ui.widget_kind and optional Text ui.name",
                ));
            }
            let tag = crate::layout_document::author_widget_tag(
                &registry,
                argument_text(request, "ui.widget_kind")?,
            )
            .ok_or_else(|| invalid("widget type is not supported by the author Palette"))?;
            let mut node = UiLayoutNode::new_with_id(
                &tag,
                match allocation {
                    Some(nonce) => {
                        cell_project::derive_domain_local_identity(nonce, "ui/widget/node", 0)?
                    }
                    None => confirmed_widget_id(asset, request, "widget"),
                },
            );
            if document.nodes.contains_key(&node.id) {
                return Err(invalid("allocated UI node identity already exists"));
            }
            node.name = unique_author_name(&document, &tag.to_ascii_lowercase(), None);
            node.text = default_widget_text(&tag).into();
            if let Some(SemanticValue::Text(value)) = request.arguments.get(&name("ui.name")) {
                node.name = value.clone();
            }
            let mut slot = if replacing {
                StoredSlot::Content {}
            } else if request.arguments.contains_key(&name("ui.slot")) {
                argument_slot(request)?
            } else {
                document
                    .default_slot(target, &registry)
                    .map_err(adapter_error)?
            };
            if tag == "BorderBeam"
                && !replacing
                && !request.arguments.contains_key(&name("ui.slot"))
            {
                apply_default_widget_size(&mut slot, 200.0, 100.0);
            }
            let index = document.nodes[&target].children.len();
            let content = if registry
                .descriptor(&tag)
                .is_some_and(|d| d.child_policy == eui::declarative::WidgetChildPolicy::Single)
            {
                let mut content = UiLayoutNode::new_with_id(
                    "AnchorPanel",
                    match allocation {
                        Some(nonce) => cell_project::derive_domain_local_identity(
                            nonce,
                            "ui/widget/default-content",
                            0,
                        )?,
                        None => confirmed_widget_id(asset, request, "content"),
                    },
                );
                if content.id == node.id || document.nodes.contains_key(&content.id) {
                    return Err(invalid(
                        "allocated UI default content identity already exists",
                    ));
                }
                content.name = unique_author_name(&document, "content", Some(&node.name));
                Some(content)
            } else {
                None
            };
            if replacing {
                document
                    .replace_content(target, node, content, &registry, budget)
                    .map_err(adapter_error)?;
            } else if let Some(content) = content {
                document
                    .add_node_with_content(
                        target,
                        index,
                        crate::layout_document::UiContentContainer { node, content },
                        slot,
                        &registry,
                        budget,
                    )
                    .map_err(adapter_error)?;
            } else {
                document
                    .add_node(target, index, node, slot, &registry, budget)
                    .map_err(adapter_error)?;
            }
        }
        "ui.widget_delete" => {
            let nodes = match request.arguments.get(&name("ui.nodes")) {
                None => vec![target],
                Some(SemanticValue::List(values)) => values
                    .iter()
                    .map(|value| {
                        let SemanticValue::Reference(reference) = value else {
                            return Err(invalid("ui.nodes requires widget references"));
                        };
                        reference_widget(reference)
                    })
                    .collect::<Result<Vec<_>, ProjectCommandError>>()?,
                _ => return Err(invalid("ui.nodes must be a list")),
            };
            document
                .delete_subtrees(nodes, &registry, budget)
                .map_err(adapter_error)?;
        }
        "ui.widget_clone" => {
            let parent = document
                .parent_of(target)
                .ok_or_else(|| invalid("cannot clone root"))?;
            let index = document.nodes[&parent]
                .children
                .iter()
                .position(|link| link.child == target)
                .expect("validated parent")
                + 1;
            let previous = *document.layout(target).expect("non-root placement");
            let policy = match previous {
                StoredSlot::Grid {
                    item,
                    horizontal,
                    vertical,
                    ..
                } => {
                    let StoredSlot::Grid { row, column, .. } = document
                        .default_slot(parent, &registry)
                        .map_err(adapter_error)?
                    else {
                        unreachable!("validated Grid parent")
                    };
                    ReparentLayout::Explicit(StoredSlot::Grid {
                        row,
                        column,
                        item,
                        horizontal,
                        vertical,
                    })
                }
                StoredSlot::Dock {
                    item,
                    horizontal,
                    vertical,
                    ..
                } => {
                    let mut slot = document
                        .default_slot(parent, &registry)
                        .map_err(adapter_error)?;
                    let StoredSlot::Dock {
                        item: next_item,
                        horizontal: next_horizontal,
                        vertical: next_vertical,
                        ..
                    } = &mut slot
                    else {
                        unreachable!("validated Dock parent")
                    };
                    *next_item = item;
                    *next_horizontal = horizontal;
                    *next_vertical = vertical;
                    ReparentLayout::Explicit(slot)
                }
                _ => ReparentLayout::Preserve,
            };
            document
                .clone_subtree(target, parent, index, policy, &registry, budget)
                .map_err(adapter_error)?;
        }
        "ui.widget_paste" => {
            if let Some(payload) = request.arguments.get(&name("ui.fragment")) {
                if request.arguments.contains_key(&name("ui.source")) {
                    return Err(invalid("ui.fragment and ui.source are mutually exclusive"));
                }
                let SemanticValue::Text(payload) = payload else {
                    return Err(invalid("ui.fragment requires versioned fragment JSON text"));
                };
                let fragment =
                    LayoutFragment::decode(payload, &registry, budget).map_err(adapter_error)?;
                document
                    .paste_fragment(&fragment, target, &registry, budget)
                    .map_err(adapter_error)?;
            } else {
                let source = reference_widget(argument_reference(request, "ui.source")?)?;
                if source == document.root || !document.nodes.contains_key(&source) {
                    return Err(invalid(
                        "clipboard source must be a current non-root widget",
                    ));
                }
                let index = document.nodes[&target].children.len();
                document
                    .clone_subtree(
                        source,
                        target,
                        index,
                        ReparentLayout::Reset,
                        &registry,
                        budget,
                    )
                    .map_err(adapter_error)?;
            }
        }
        "ui.widget_duplicate" => {
            if let Some(edits_val) = request.arguments.get(&name("ui.edits")) {
                if request.arguments.contains_key(&name("ui.nodes")) {
                    return Err(invalid("ui.edits and ui.nodes are mutually exclusive"));
                }
                let SemanticValue::List(values) = edits_val else {
                    return Err(invalid("ui.edits must be a list"));
                };
                if values.is_empty() {
                    return Err(invalid("ui.edits must not be empty"));
                }
                let mut nodes = Vec::with_capacity(values.len());
                let mut overrides = BTreeMap::new();
                for value in values {
                    let SemanticValue::Object(fields) = value else {
                        return Err(invalid("ui.edits entries must be objects"));
                    };
                    if fields.len() != 2 {
                        return Err(invalid(
                            "each edit requires exactly ui.node and ui.slot",
                        ));
                    }
                    let Some(SemanticValue::Reference(reference)) = fields.get(&name("ui.node"))
                    else {
                        return Err(invalid("edit requires ui.node reference"));
                    };
                    let slot = fields
                        .get(&name("ui.slot"))
                        .ok_or_else(|| invalid("edit requires ui.slot"))?;
                    let node_id = reference_widget(reference)?;
                    let stored_slot: StoredSlot =
                        serde_json::from_value(semantic_json(slot)?).map_err(adapter_error)?;
                    if overrides.insert(node_id, stored_slot).is_some() {
                        return Err(invalid("ui.edits contains duplicate ui.node"));
                    }
                    nodes.push(node_id);
                }
                document
                    .duplicate_subtrees_with_slots(&nodes, &overrides, &registry, budget)
                    .map_err(adapter_error)?;
            } else {
                let nodes = match request.arguments.get(&name("ui.nodes")) {
                    None => vec![target],
                    Some(SemanticValue::List(values)) => values
                        .iter()
                        .map(|value| {
                            let SemanticValue::Reference(reference) = value else {
                                return Err(invalid("ui.nodes requires widget references"));
                            };
                            reference_widget(reference)
                        })
                        .collect::<Result<Vec<_>, ProjectCommandError>>()?,
                    _ => return Err(invalid("ui.nodes must be a list")),
                };
                document
                    .duplicate_subtrees(&nodes, &registry, budget)
                    .map_err(adapter_error)?;
            }
        }
        "ui.widget_reorder" => document
            .reorder(target, index(request)?, &registry, budget)
            .map_err(adapter_error)?,
        "ui.widget_reparent" => {
            let parent = reference_widget(argument_reference(request, "ui.parent")?)?;
            let policy = match request.arguments.get(&name("ui.layout_policy")) {
                None => ReparentLayout::Preserve,
                Some(SemanticValue::Text(v)) if v == "preserve" => ReparentLayout::Preserve,
                Some(SemanticValue::Text(v)) if v == "reset" => ReparentLayout::Reset,
                Some(SemanticValue::Text(v)) if v == "explicit" => {
                    ReparentLayout::Explicit(argument_slot(request)?)
                }
                _ => return Err(invalid("layout policy must be preserve, reset or explicit")),
            };
            if request.arguments.contains_key(&name("ui.slot"))
                && !matches!(policy, ReparentLayout::Explicit(_))
            {
                return Err(invalid("ui.slot requires explicit layout policy"));
            }
            document
                .reparent(target, parent, index(request)?, policy, &registry, budget)
                .map_err(adapter_error)?;
        }
        "ui.properties_set" => {
            for edit in property_edits.expect("batch was validated before traversal") {
                apply_property(&mut document, edit.node, &edit.property, &edit.value)?;
            }
        }
        "ui.property_set" => {
            let key = argument_text(request, "ui.property_name")?;
            let value = argument(request, "ui.property_value")?;
            apply_property(&mut document, target, key, value)?;
        }
        "ui.binding_set" => {
            let node = document.nodes.get_mut(&target).expect("validated target");
            node.attributes.insert(
                "bind".into(),
                argument_text(request, "ui.binding_path")?.into(),
            );
            node.attributes.insert(
                "bind-property".into(),
                argument_text(request, "ui.binding_property")?.into(),
            );
        }
        _ => return Err(invalid("unsupported current UI operation")),
    }
    let output = adapter.encode_layout(&document)?;
    // 仅已显式登记的完整字节 no-op 可以不消耗作者版本；此时原请求、引用、
    // 完整 reducer 和 canonical codec 均已执行。Core 仍须核双空 Diff/依赖等证明。
    let next = if adapter.supports_byte_noop_action(request) && output.as_slice() == bytes {
        revision
    } else {
        revision
            .checked_add(1)
            .ok_or_else(|| invalid("UI revision exhausted"))?
    };
    let after = snapshot(asset, next, &document)?;
    let mut diff =
        cell_semantics::diff_complete_snapshots(&before, &after).map_err(adapter_error)?;
    let mut reverse_diff =
        cell_semantics::diff_complete_snapshots(&after, &before).map_err(adapter_error)?;
    if let Some(previous) = structure_before.filter(|previous| previous != &output) {
        // 完整记录保留 Slot 的显式字段及浮点符号位，不能仅依赖数值 PartialEq。
        let old = SemanticValue::Text(String::from_utf8(previous).map_err(adapter_error)?);
        let new = SemanticValue::Text(String::from_utf8(output.clone()).map_err(adapter_error)?);
        let change = |before, after| cell_semantics::SemanticChange::PropertyChanged {
            target: widget_ref(asset, document.root),
            property: name("ui.structure_record"),
            before: Some(before),
            after: Some(after),
        };
        diff.changes.insert(0, change(old.clone(), new.clone()));
        reverse_diff.changes.insert(0, change(new, old));
    }
    Ok(ProjectDomainApplyResult {
        bytes: output,
        diff,
        reverse_diff,
    })
}

/// 同一正式请求重准备／冷恢复分配相同新身份；新作者基线不复用退休身份。
pub(super) fn confirmed_widget_id(
    asset: AssetId,
    request: &SemanticActionRequest,
    role: &str,
) -> crate::UiNodeId {
    if blueprint_editor::behavior::author_identity::current_context().is_some() {
        return blueprint_editor::behavior::author_identity::confirmed_fresh(role)
            .expect("the owning confirmed author scope has validated its bounded role");
    }
    cell_id::NamespacedIdGenerator::new(*request.request_id.as_raw()).derive(format!(
        "ui/confirmed-widget/1/{asset}/{}/{}/{role}",
        request
            .expected_revision
            .expect("validated author revision"),
        request.operation,
    ))
}
pub(crate) fn default_widget_text(tag: &str) -> &'static str {
    match tag {
        "Button" => "按钮",
        "Label" => "标签",
        "Typography" => "段落文本",
        "MathFormula" => "y=ax^2+bx+c",
        _ => "",
    }
}

fn apply_default_widget_size(slot: &mut StoredSlot, width_px: f32, height_px: f32) {
    use crate::layout_document::StoredLength;
    match slot {
        StoredSlot::Canvas { width, height, .. } => {
            *width = StoredLength::Pixels(width_px);
            *height = StoredLength::Pixels(height_px);
        }
        StoredSlot::Anchor { item, .. }
        | StoredSlot::Overlay { item, .. }
        | StoredSlot::Linear { item, .. }
        | StoredSlot::Wrap { item, .. }
        | StoredSlot::Dock { item, .. }
        | StoredSlot::Grid { item, .. } => {
            item.width = StoredLength::Pixels(width_px);
            item.height = StoredLength::Pixels(height_px);
        }
        StoredSlot::Content {} => {}
    }
}
pub(super) fn unique_author_name(document: &LayoutDocument, base: &str, reserved: Option<&str>) -> String {
    let used: BTreeSet<&str> = document
        .nodes
        .values()
        .map(|node| node.name.as_str())
        .chain(reserved)
        .collect();
    if !used.contains(base) {
        return base.into();
    }
    for suffix in 2.. {
        let candidate = format!("{base}_{suffix}");
        if !used.contains(candidate.as_str()) {
            return candidate;
        }
    }
    unreachable!("document node budget bounds occupied names")
}

pub(super) fn index(request: &SemanticActionRequest) -> Result<usize, ProjectCommandError> {
    usize::try_from(argument_integer(request, "ui.index")?)
        .map_err(|_| invalid("index must be nonnegative"))
}
pub(super) fn argument_slot(request: &SemanticActionRequest) -> Result<StoredSlot, ProjectCommandError> {
    serde_json::from_value(semantic_json(argument(request, "ui.slot")?)?).map_err(adapter_error)
}

pub(super) fn apply_property(
    document: &mut LayoutDocument,
    target: NodeId,
    key: &str,
    value: &SemanticValue,
) -> Result<(), ProjectCommandError> {
    if document
        .nodes
        .get(&target)
        .is_some_and(|n| n.resource_instance.is_some())
        && !matches!(key, "name" | "visible")
    {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "resource instance source/body are readonly; use typed resource rebind, constructor Property or caller Slot commands",
        ));
    }
    match key {
        "name" => LayoutPropertyDelta::prepare(
            document,
            target,
            LayoutProperty::Name,
            LayoutPropertyValue::Name(text(value)?.into()),
        )
        .map_err(adapter_error)?
        .apply(document)
        .map_err(adapter_error)?,
        "text" => LayoutPropertyDelta::prepare(
            document,
            target,
            LayoutProperty::Text,
            LayoutPropertyValue::Text(text(value)?.into()),
        )
        .map_err(adapter_error)?
        .apply(document)
        .map_err(adapter_error)?,
        "visible" => LayoutPropertyDelta::prepare(
            document,
            target,
            LayoutProperty::Visible,
            LayoutPropertyValue::Visible(boolean(value)?),
        )
        .map_err(adapter_error)?
        .apply(document)
        .map_err(adapter_error)?,
        key if key.starts_with("attribute.") => {
            let attribute = key.strip_prefix("attribute.").expect("checked prefix");
            let tag = document
                .nodes
                .get(&target)
                .ok_or_else(|| invalid("target UI node is missing"))?
                .tag
                .as_str();
            if crate::layout_document::bypass_attribute_for(tag, attribute) {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "reserved UI attribute: use discovered typed name/text/visible or ui.layout_set; attribute.style is unsupported, use ui.allowed_properties individual style fields",
                ));
            }

            let value = if value == &SemanticValue::Null {
                None
            } else {
                Some(text(value)?.into())
            };
            LayoutPropertyDelta::prepare(
                document,
                target,
                LayoutProperty::Attribute(attribute.into()),
                LayoutPropertyValue::Attribute(value),
            )
            .map_err(adapter_error)?
            .apply(document)
            .map_err(adapter_error)?;
        }
        _ => {
            return Err(invalid("current external placement must use ui.layout_set"));
        }
    }
    Ok(())
}

pub(super) fn parse_property_edits(
    asset: AssetId,
    document: &LayoutDocument,
    request: &SemanticActionRequest,
) -> Result<Vec<crate::author_commands::UiPropertyEdit>, ProjectCommandError> {
    use crate::author_commands::{
        MAX_PROPERTY_BATCH_BYTES, MAX_PROPERTY_EDITS, UiAuthorCommandPlan, UiPropertyEdit,
        validate_property_value,
    };
    let error = |error: crate::author_commands::UiAuthorPlanError| {
        ProjectCommandError::new(
            if error.code == cell_project::ProjectSessionErrorCode::BudgetExceeded {
                ProjectErrorCode::BudgetExceeded
            } else {
                ProjectErrorCode::InvalidRequest
            },
            error.message,
        )
    };
    if request.arguments.len() != 1 {
        return Err(invalid("ui.properties_set requires only ui.edits"));
    }
    let Some(SemanticValue::List(values)) = request.arguments.get(&name("ui.edits")) else {
        return Err(invalid("ui.edits must be a list"));
    };
    if values.is_empty() || values.len() > MAX_PROPERTY_EDITS {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "property batch requires 1..=256 edits",
        ));
    }
    let mut edits = Vec::with_capacity(values.len());
    let mut bytes = 0usize;
    for value in values {
        let SemanticValue::Object(fields) = value else {
            return Err(invalid("property edit must be an object"));
        };
        if fields.len() != 3 {
            return Err(invalid(
                "property edit requires exactly ui.node, ui.property_name and ui.property_value",
            ));
        }
        let Some(SemanticValue::Reference(reference)) = fields.get(&name("ui.node")) else {
            return Err(invalid("property edit requires full ui.node reference"));
        };
        let Some(SemanticValue::Text(property)) = fields.get(&name("ui.property_name")) else {
            return Err(invalid("property name must be text"));
        };
        let value = fields
            .get(&name("ui.property_value"))
            .ok_or_else(|| invalid("missing property value"))?;
        bytes = bytes
            .checked_add(validate_property_value(property, value).map_err(error)?)
            .filter(|n| *n <= MAX_PROPERTY_BATCH_BYTES)
            .ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "property batch exceeds 64 KiB",
                )
            })?;
        validate_ref(asset, document, reference)?;
        edits.push(UiPropertyEdit {
            node: reference_widget(reference)?,
            property: property.clone(),
            value: value.clone(),
        });
    }
    // Same pure policy, duplicate detection and encoded-argument budget as the frontend plan.
    UiAuthorCommandPlan::properties_set(Some(asset), edits.clone()).map_err(error)?;
    Ok(edits)
}
