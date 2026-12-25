//! UI 布局文档构建校验、引用校验、语义节点快照投影与资源来源投影。

use super::*;

pub(super) fn semantic_attributes(
    value: &SemanticValue,
) -> Result<BTreeMap<String, String>, ProjectCommandError> {
    let SemanticValue::List(entries) = value else {
        return Err(invalid("ui.attributes patch must be an object list"));
    };
    let mut attributes = BTreeMap::new();
    for entry in entries {
        let SemanticValue::List(pair) = entry else {
            return Err(invalid(
                "ui.attributes patch entry must be a key/value pair",
            ));
        };
        let [SemanticValue::Text(key), SemanticValue::Text(value)] = pair.as_slice() else {
            return Err(invalid("ui.attributes patch entry must contain two texts"));
        };
        if attributes.insert(key.clone(), value.clone()).is_some() {
            return Err(invalid("ui.attributes patch contains duplicate keys"));
        }
    }
    Ok(attributes)
}

pub(in super::super::super) fn validate_build(
    document: &LayoutDocument,
    registry: &WidgetFactoryRegistry,
) -> Result<(), ProjectCommandError> {
    let parts = document
        .builtin_ir_parts(registry, LayoutBudget::default())
        .map_err(adapter_error)?;
    validate_build_parts(document, registry, parts, false).map(|_| ())
}

/// sealed fresh decode已经完成同Doc/registry/budget的tree检查；只复用该
/// 完整结果，不略过下面的原Widget/factory/style author build。
#[cfg(test)]
pub(in super::super::super) fn validate_build_with_stage(
    decoded: &crate::layout_document::composition::RetainedDecoded<'_>,
) -> Result<Option<u64>, ProjectCommandError> {
    validate_build_parts(
        decoded.document(),
        decoded.registry(),
        decoded.builtin_parts(),
        true,
    )
}

pub(super) fn validate_build_parts(
    document: &LayoutDocument,
    registry: &WidgetFactoryRegistry,
    parts: Vec<crate::layout_document::LoweredLayoutDocument>,
    project_stage: bool,
) -> Result<Option<u64>, ProjectCommandError> {
    let styles = eui::StyleSheet::parse(&document.stylesheet).map_err(adapter_error)?;
    let stage = if project_stage && parts.len() == 1 {
        super::super::retained_open_usage::ir_stage(&parts[0].document.root, registry)
    } else {
        None
    };
    let mut pending = parts;
    while let Some(part) = pending.pop() {
        #[cfg(test)]
        AUTHOR_BUILD_PASSES.with(|value| value.set(value.get() + 1));
        part.document
            .validate_authoring(&styles, registry)
            .map_err(adapter_error)?;
    }
    Ok(stage)
}

pub(super) fn validate_ref(
    asset: AssetId,
    document: &LayoutDocument,
    reference: &SemanticRef,
) -> Result<(), ProjectCommandError> {
    let id = reference_widget(reference)?;
    if *reference != widget_ref(asset, id) || !document.nodes.contains_key(&id) {
        return Err(invalid(
            "UI reference must identify an existing widget in the current document",
        ));
    }
    Ok(())
}

pub(in super::super::super) fn snapshot(
    asset: AssetId,
    revision: u64,
    document: &LayoutDocument,
) -> Result<SemanticSnapshot, ProjectCommandError> {
    snapshot_in(asset, revision, document, true, document)
}
/// Immutable UI property cache only. Wide host declarations are read via their
/// owning Blueprint projection, never copied merely to discard their rows.
#[cfg(test)]
pub(in super::super::super) fn cached_widget_snapshot(
    asset: AssetId,
    revision: u64,
    document: &LayoutDocument,
) -> Result<SemanticSnapshot, ProjectCommandError> {
    snapshot_in(asset, revision, document, false, document)
}
pub(in super::super::super) fn snapshot_in(
    asset: AssetId,
    revision: u64,
    document: &LayoutDocument,
    include_behavior: bool,
    behavior_nodes: &dyn crate::behavior::UiBehaviorNodes,
) -> Result<SemanticSnapshot, ProjectCommandError> {
    let index = document.build_index().map_err(adapter_error)?;
    let mut snapshot = SemanticSnapshot::new(name("cell.ui"), revision);
    cell_ui_eui::with_author_registry(|registry| {
        for node in document.nodes.values() {
            snapshot.nodes.push(widget_row(
                asset,
                document,
                node,
                &document.stylesheet,
                &document.plot_curves,
                index.parent_of(node.id).and_then(|id| document.node(id)),
                index.layout(node.id),
                include_behavior,
                registry,
            )?);
        }
        Ok::<(), ProjectCommandError>(())
    })?;
    if include_behavior
        && document
            .attachment
            .as_ref()
            .is_none_or(|a| a.inline_definition().is_some())
    {
        let mut behavior = blueprint_editor::attachment_authoring::shared_attachment_snapshot(
            asset.into_raw(),
            revision,
            document.attachment.as_ref(),
            None,
            &crate::behavior::UiBehaviorHost {
                asset: Some(asset),
                document: behavior_nodes,
            },
        )?;
        if document
            .attachment
            .as_ref()
            .is_some_and(|a| a.inline_definition().is_some())
            && let Some(node) = behavior
                .nodes
                .iter_mut()
                .find(|n| n.reference.kind.as_str() == "behavior.attachment")
        {
            node.affordances.extend(
                crate::discovery::schema_ref()
                    .operations
                    .iter()
                    .filter(|o| o.action.operation.as_str() == "behavior.extract_shared")
                    .map(|o| o.action.clone()),
            );
        }
        snapshot.nodes.extend(behavior.nodes);
    }
    for slot in document.public_slots.values() {
        let reference = SemanticRef::document_path(
            name("ui.public_slot"),
            asset.into_raw(),
            SemanticPath::new(format!("ui/public-slot/{}", slot.id)).map_err(adapter_error)?,
        );
        snapshot.nodes.push(SemanticNode {reference:reference.clone(),kind:name("ui.public_slot"),label:slot.name.clone(),description:Some("Declared local builtin container; runtime caller content retains its own author source".into()),state:Default::default(),properties:BTreeMap::from([readonly_property("ui.slot_declaration",json_semantic(serde_json::to_value(slot).map_err(adapter_error)?)?),readonly_property("ui.slot_target",SemanticValue::Reference(Box::new(widget_ref(asset,slot.target))))]),relations:vec![SemanticRelation {kind:name("semantic.contained_by"),source:reference,target:widget_ref(asset,document.root),label:None}],affordances:Vec::new(),origin:None});
    }
    if include_behavior
        && let Some(attachment) = &document.attachment
        && let Some(definition) = attachment.source.inline_definition()
    {
        crate::plot_authoring::enrich_catalog(
            &mut snapshot,
            asset,
            document,
            definition,
            None,
            None,
            None,
        )?;
    }
    snapshot.canonicalize();
    Ok(snapshot)
}
pub(crate) fn widget_row(
    asset: AssetId,
    document: &LayoutDocument,
    node: &UiLayoutNode,
    stylesheet: &str,
    curves: &[cell_ui::plot::PlotCurveBinding],
    parent: Option<&UiLayoutNode>,
    slot: Option<&StoredSlot>,
    include_behavior: bool,
    registry: &eui::WidgetFactoryRegistry,
) -> Result<SemanticNode, ProjectCommandError> {
    let reference = widget_ref(asset, node.id);
    let mut properties = BTreeMap::from([
        property("ui.name", SemanticValue::Text(node.name.clone())),
        property("ui.text", SemanticValue::Text(node.text.clone())),
        property("ui.tag", SemanticValue::Text(node.tag.clone())),
        property("ui.visible", SemanticValue::Bool(node.visible)),
        readonly_property(
            "ui.allowed_properties",
            json_semantic(crate::property_discovery::allowed_properties(
                &registry, &node.tag,
            ))?,
        ),
        readonly_property(
            "ui.behavior_events",
            crate::behavior::event_capabilities_in(node, Some(node.id)),
        ),
        property(
            "ui.attributes",
            json_semantic(serde_json::to_value(&node.attributes).map_err(adapter_error)?)?,
        ),
        property(
            "ui.children",
            SemanticValue::List(
                node.children
                    .iter()
                    .map(|link| SemanticValue::Reference(Box::new(widget_ref(asset, link.child))))
                    .collect(),
            ),
        ),
        // Complete ordered edges include every Slot field, including explicit defaults.
        property(
            "ui.child_links",
            json_semantic(serde_json::to_value(&node.children).map_err(adapter_error)?)?,
        ),
        // 直接序列化真实父边。语义 Number 的相等比较会合并 ±0，
        // 此精确文本见证保留所有 f32 位对应的规范字节及显式 Slot 字段。
        readonly_property(
            "ui.child_links_canonical",
            SemanticValue::Text(serde_json::to_string(&node.children).map_err(adapter_error)?),
        ),
    ]);
    if let Some(instance) = &node.resource_instance {
        properties.insert(
            name("ui.resource_instance"),
            readonly_property(
                "ui.resource_instance",
                json_semantic(serde_json::to_value(instance).map_err(adapter_error)?)?,
            )
            .1,
        );
    }
    if node.id == document.root {
        properties.extend([
            property(
                "ui.plot_curves",
                json_semantic(serde_json::to_value(curves).map_err(adapter_error)?)?,
            ),
            property(
                "ui.public_slots",
                json_semantic(
                    serde_json::to_value(&document.public_slots).map_err(adapter_error)?,
                )?,
            ),
        ]);
        if include_behavior {
            properties.extend([property(
                "ui.attachment",
                json_semantic(serde_json::to_value(&document.attachment).map_err(adapter_error)?)?,
            )]);
        }
        properties.extend([
            readonly_property(
                "ui.behavior_owner_events",
                crate::behavior::event_capabilities_in(node, None),
            ),
            property(
                "ui.document_title",
                SemanticValue::Text(document.title.clone()),
            ),
            readonly_property("ui.stylesheet", SemanticValue::Text(stylesheet.to_owned())),
            property(
                "ui.schema_version",
                SemanticValue::Integer(document.schema_version.into()),
            ),
        ]);
    }
    if let Some(slot) = slot {
        properties.insert(
            name("ui.slot"),
            property("ui.slot", UiProjectAdapter::slot_value(slot)?).1,
        );
    }
    let relations = parent
        .map(|p| p.id)
        .map(|parent| SemanticRelation {
            kind: name("semantic.contained_by"),
            source: reference.clone(),
            target: widget_ref(asset, parent),
            label: None,
        })
        .into_iter()
        .collect();
    let affordances = crate::discovery::schema_ref()
        .operations
        .iter()
        .filter(|op| match op.action.operation.as_str() {
            "ui.widget_delete"
            | "ui.widget_clone"
            | "ui.widget_duplicate"
            | "ui.widget_reorder"
            | "ui.widget_reparent"
            | "ui.layout_set" => node.id != document.root,
            "ui.widget_create" | "ui.widget_paste" => {
                LayoutDocument::default_slot_for_node(node, registry).is_ok()
            }
            "ui.widget_replace_content" => {
                matches!(
                    registry.descriptor_ref(&node.tag).map(|d| d.child_policy),
                    Some(eui::WidgetChildPolicy::Single | eui::WidgetChildPolicy::OptionalSingle)
                ) && registry.layout_descriptor(&node.tag).map(|d| d.child_slot)
                    == Some(eui::declarative::SlotParentKind::None)
            }
            "ui.resource_instance_create" => {
                node.resource_instance.is_none()
                    && LayoutDocument::default_slot_for_node(node, registry).is_ok()
            }
            "ui.resource_instance_rebind"
            | "ui.constructor_property_set"
            | "ui.slot_content_attach" => node.resource_instance.is_some(),
            "ui.public_slot_declare" => {
                node.resource_instance.is_none()
                    && registry.descriptor_ref(&node.tag).is_some_and(|d| {
                        matches!(
                            d.child_policy,
                            eui::WidgetChildPolicy::Single
                                | eui::WidgetChildPolicy::Multiple
                                | eui::WidgetChildPolicy::KeyedMultiple
                        )
                    })
            }
            "ui.public_slot_remove" => {
                node.id == document.root && !document.public_slots.is_empty()
            }
            "ui.slot_content_detach" => parent.is_some_and(|p| p.resource_instance.is_some()),
            "ui.stylesheet_set" => node.id == document.root,
            "ui.plot_curve_create" | "ui.plot_curve_set" => {
                node.tag == "Plot" && node.resource_instance.is_none()
            }
            "ui.plot_curve_remove" => {
                node.tag == "Plot" && curves.iter().any(|curve| curve.target == node.id)
            }
            "ui.property_binding_set" | "ui.property_binding_remove" => {
                node.resource_instance.is_none()
            }
            "ui.binding_set" => node.resource_instance.is_none(),
            _ => true,
        })
        .map(|op| op.action.clone())
        .collect();
    Ok(SemanticNode {
        reference,
        kind: name("ui.widget.layout"),
        label: node.name.clone(),
        description: Some(node.tag.clone()),
        state: SemanticState {
            enabled: node.visible,
            ..Default::default()
        },
        properties,
        relations,
        affordances,
        origin: Some(SemanticOrigin {
            source_kind: name("ui.editor_widget"),
            document: Some(asset.into_raw()),
            path: Some(format!("ui/widget/{}", node.id)),
            span: None,
        }),
    })
}

pub(in super::super::super) fn snapshot_with_attachment_source(
    asset: AssetId,
    revision: u64,
    document: &LayoutDocument,
    resolved: Option<blueprint_editor::attachment_authoring::ResolvedAttachmentDefinition<'_>>,
) -> Result<SemanticSnapshot, ProjectCommandError> {
    let mut snapshot = snapshot(asset, revision, document)?;
    if document
        .attachment
        .as_ref()
        .is_some_and(|a| a.inline_definition().is_none())
    {
        let behavior = blueprint_editor::attachment_authoring::shared_attachment_snapshot(
            asset.into_raw(),
            revision,
            document.attachment.as_ref(),
            resolved,
            &crate::behavior::UiBehaviorHost {
                asset: Some(asset),
                document,
            },
        )?;
        snapshot.nodes.extend(behavior.nodes);
    }
    snapshot.canonicalize();
    Ok(snapshot)
}

/// Temporary source-discovery view only. It never allocates author identities,
/// produces a Diff or replaces a confirmed document.
pub(in super::super::super) fn project_resource_sources(
    adapter: &UiProjectAdapter,
    asset: AssetId,
    document: &mut LayoutDocument,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    cell_project::validate_domain_request(&crate::discovery::schema(), request)?;
    validate_ref(asset, document, &request.target)?;
    resource_actions::project_sources(adapter, document, request)
}
