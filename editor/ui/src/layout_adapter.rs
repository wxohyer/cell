//! Current UI baseline Project integration.
use super::*;
use crate::layout_delta::{LayoutProperty, LayoutPropertyDelta, LayoutPropertyValue};
#[allow(unused_imports)]
use crate::layout_document::{EuiSlotExt, IntoStoredSlot};
use crate::layout_document::{
    LayoutBudget, LayoutDocument, LayoutFragment, ReparentLayout, StoredSlot, UiLayoutNode,
};
use eui::WidgetFactoryRegistry;
#[cfg(test)]
thread_local! {static AUTHOR_BUILD_PASSES:std::cell::Cell<u64>=const {std::cell::Cell::new(0)};}
#[cfg(test)]
pub(super) fn reset_author_build_passes() {
    AUTHOR_BUILD_PASSES.with(|value| value.set(0));
}
#[cfg(test)]
pub(super) fn author_build_passes() -> u64 {
    AUTHOR_BUILD_PASSES.with(std::cell::Cell::get)
}

/// 完整Adapter opener的唯一输入专线。只能从原始bytes实际decode+Widget检查
/// 构造，独占Doc/refs且保留raw借用；不接受替换Doc、无Clone/可变或Serde入口。
pub(crate) struct FullyValidatedOpening<'raw> {
    owner: AssetId,
    raw: &'raw [u8],
    document: LayoutDocument,
    references: Vec<cell_project::ProjectDomainAssetReference>,
    rules: Option<super::retained_open_proof::RuleKey>,
    budget: LayoutBudget,
}
impl<'raw> FullyValidatedOpening<'raw> {
    pub(super) fn decode(
        adapter: &UiProjectAdapter,
        owner: AssetId,
        raw: &'raw [u8],
    ) -> Result<Self, ProjectCommandError> {
        let registry = cell_ui_eui::author_registry();
        let budget = LayoutBudget::default();
        let document = decode_layout_with_registry(raw, &registry, budget)?;
        let references = super::resource_relations::references(&document);
        let rules = super::retained_open_proof::current_rules(adapter).filter(|rules| {
            rules.budget() == budget
                && super::retained_open_proof::eligible(&document, &registry, &references)
        });
        Ok(Self {
            owner,
            raw,
            document,
            references,
            rules,
            budget,
        })
    }
    pub(crate) fn into_parts(
        self,
    ) -> (
        AssetId,
        &'raw [u8],
        LayoutDocument,
        Vec<cell_project::ProjectDomainAssetReference>,
        Option<super::retained_open_proof::RuleKey>,
        LayoutBudget,
    ) {
        (
            self.owner,
            self.raw,
            self.document,
            self.references,
            self.rules,
            self.budget,
        )
    }
}

fn decode_layout_with_registry(
    bytes: &[u8],
    registry: &WidgetFactoryRegistry,
    budget: LayoutBudget,
) -> Result<LayoutDocument, ProjectCommandError> {
    let document = LayoutDocument::decode(bytes, registry, budget).map_err(adapter_error)?;
    validate_build(&document, registry)?;
    Ok(document)
}
#[path = "resource_actions.rs"]
mod resource_actions;
use resource_actions::apply_resource_request;

#[cfg(test)]
#[path = "content_replace_action_tests.rs"]
mod content_replace_action_tests;
#[cfg(test)]
#[path = "layout_fragment_action_tests.rs"]
mod fragment_action_tests;
#[cfg(test)]
#[path = "property_batch_tests.rs"]
mod property_batch_tests;
#[cfg(test)]
#[path = "resource_action_tests.rs"]
mod resource_action_tests;

/// A complete, identity-checked change of only a Label's authored font-size override.
/// The preview must resolve CSS and theme sources after applying this author projection.
#[derive(Clone, Debug)]
pub struct LabelFontPatch {
    pub target: NodeId,
    before: BTreeMap<String, String>,
    after: BTreeMap<String, String>,
}

impl LabelFontPatch {
    pub fn is_applied_to(&self, document: &LayoutDocument) -> bool {
        document
            .nodes
            .get(&self.target)
            .is_some_and(|node| node.tag == "Label" && node.attributes == self.after)
    }
    pub fn prepare(
        asset: AssetId,
        document: &LayoutDocument,
        diff: &cell_semantics::SemanticDiff,
    ) -> Result<Self, ProjectCommandError> {
        let [
            SemanticChange::PropertyChanged {
                target,
                property,
                before: Some(before),
                after: Some(after),
            },
        ] = diff.changes.as_slice()
        else {
            return Err(invalid("not a single Label font patch"));
        };
        validate_ref(asset, document, target)?;
        let id = reference_widget(target)?;
        let node = &document.nodes[&id];
        if node.tag != "Label" || property.as_str() != "ui.attributes" {
            return Err(invalid("not a Label attribute patch"));
        }
        let before = semantic_attributes(before)?;
        let after = semantic_attributes(after)?;
        if node.attributes != before || before == after {
            return Err(invalid("Label patch baseline mismatch or no change"));
        }
        if before
            .iter()
            .chain(after.iter())
            .any(|(key, _)| key != "font-size" && before.get(key) != after.get(key))
        {
            return Err(invalid("Label patch changes fields other than font-size"));
        }
        Ok(Self {
            target: id,
            before,
            after,
        })
    }

    pub fn validate(&self, document: &LayoutDocument) -> Result<(), ProjectCommandError> {
        if document
            .nodes
            .get(&self.target)
            .is_none_or(|node| node.tag != "Label" || node.attributes != self.before)
        {
            return Err(invalid("Label patch target or baseline changed"));
        }
        Ok(())
    }

    pub fn element(
        &self,
        document: &LayoutDocument,
    ) -> Result<eui::UiElement, ProjectCommandError> {
        self.validate(document)?;
        let node = &document.nodes[&self.target];
        let mut attributes = self.after.clone();
        attributes.insert("id".into(), node.name.clone());
        Ok(eui::UiElement {
            source_key: None,
            tag: node.tag.clone(),
            attributes,
            text: node.text.clone(),
            children: Vec::new(),
        })
    }

    pub fn apply(&self, document: &mut LayoutDocument) -> Result<(), ProjectCommandError> {
        self.validate(document)?;
        document
            .nodes
            .get_mut(&self.target)
            .expect("validated Label")
            .attributes
            .clone_from(&self.after);
        Ok(())
    }
}

impl UiProjectAdapter {
    pub fn plot_curve_value(
        curve: &cell_ui::plot::PlotCurveBinding,
    ) -> Result<SemanticValue, ProjectCommandError> {
        curve.validate_values().map_err(invalid)?;
        typed_semantic(serde_json::to_value(curve).map_err(adapter_error)?)
    }
    pub fn widget_reference(asset: AssetId, node: crate::UiNodeId) -> SemanticRef {
        widget_ref(asset, node)
    }
    pub fn public_slot_reference(asset: AssetId, slot: crate::UiPublicSlotId) -> SemanticRef {
        SemanticRef::document_path(
            name("ui.public_slot"),
            asset.into_raw(),
            SemanticPath::new(format!("ui/public-slot/{slot}")).expect("typed UI public slot path"),
        )
    }
    pub fn resource_reference_value(
        reference: &cell_project::ProjectDomainAssetReference,
    ) -> Result<SemanticValue, ProjectCommandError> {
        typed_semantic(serde_json::to_value(reference).map_err(adapter_error)?)
    }
    pub fn constructor_property_value(
        property: &crate::resource_instance::UiConstructorProperty,
    ) -> Result<SemanticValue, ProjectCommandError> {
        typed_semantic(serde_json::to_value(property).map_err(adapter_error)?)
    }
    /// Typed Slot action value. Every nested object key uses the semantic ui. namespace.
    pub fn slot_value(slot: &StoredSlot) -> Result<SemanticValue, ProjectCommandError> {
        slot.validate().map_err(adapter_error)?;
        typed_semantic(serde_json::to_value(slot).map_err(adapter_error)?)
    }
    /// Create the unique current UI baseline document.
    pub fn create_layout_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        // User-authored UI documents start with an OverlayPanel, matching the
        // runtime composition used by the editor preview and UE-style widget roots.
        let mut root = UiLayoutNode::new_with_id("OverlayPanel", Self::initial_root(asset));
        root.name = "root".into();
        let document = LayoutDocument::new("UI Document", root);
        self.encode_layout(&document)
    }
    pub fn decode_layout(&self, bytes: &[u8]) -> Result<LayoutDocument, ProjectCommandError> {
        let registry = cell_ui_eui::author_registry();
        decode_layout_with_registry(bytes, &registry, LayoutBudget::default())
    }
    pub fn encode_layout(&self, document: &LayoutDocument) -> Result<Vec<u8>, ProjectCommandError> {
        let registry = cell_ui_eui::author_registry();
        validate_build(document, &registry)?;
        document
            .encode(&registry, LayoutBudget::default())
            .map_err(adapter_error)
    }
}

fn semantic_attributes(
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

pub(super) fn validate_build(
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
pub(super) fn validate_build_with_stage(
    decoded: &crate::layout_document::composition::RetainedDecoded<'_>,
) -> Result<Option<u64>, ProjectCommandError> {
    validate_build_parts(
        decoded.document(),
        decoded.registry(),
        decoded.builtin_parts(),
        true,
    )
}

fn validate_build_parts(
    document: &LayoutDocument,
    registry: &WidgetFactoryRegistry,
    parts: Vec<crate::layout_document::LoweredLayoutDocument>,
    project_stage: bool,
) -> Result<Option<u64>, ProjectCommandError> {
    let styles = eui::StyleSheet::parse(&document.stylesheet).map_err(adapter_error)?;
    let stage = if project_stage && parts.len() == 1 {
        super::retained_open_usage::ir_stage(&parts[0].document.root, registry)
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

fn validate_ref(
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

pub(super) fn snapshot(
    asset: AssetId,
    revision: u64,
    document: &LayoutDocument,
) -> Result<SemanticSnapshot, ProjectCommandError> {
    let registry = cell_ui_eui::author_registry();
    let index = document.build_index().map_err(adapter_error)?;
    let mut snapshot = SemanticSnapshot::new(name("cell.ui"), revision);
    for node in document.nodes.values() {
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
                crate::behavior::event_capabilities(document, Some(node.id)),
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
                        .map(|link| {
                            SemanticValue::Reference(Box::new(widget_ref(asset, link.child)))
                        })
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
                    json_semantic(
                        serde_json::to_value(&document.plot_curves).map_err(adapter_error)?,
                    )?,
                ),
                property(
                    "ui.public_slots",
                    json_semantic(
                        serde_json::to_value(&document.public_slots).map_err(adapter_error)?,
                    )?,
                ),
                property(
                    "ui.attachment",
                    json_semantic(
                        serde_json::to_value(&document.attachment).map_err(adapter_error)?,
                    )?,
                ),
            ]);
            properties.extend([
                readonly_property(
                    "ui.behavior_owner_events",
                    crate::behavior::event_capabilities(document, None),
                ),
                property(
                    "ui.document_title",
                    SemanticValue::Text(document.title.clone()),
                ),
                readonly_property(
                    "ui.stylesheet",
                    SemanticValue::Text(document.stylesheet.clone()),
                ),
                property(
                    "ui.schema_version",
                    SemanticValue::Integer(document.schema_version.into()),
                ),
            ]);
        }
        if let Some(slot) = index.layout(node.id) {
            properties.insert(
                name("ui.slot"),
                property("ui.slot", UiProjectAdapter::slot_value(slot)?).1,
            );
        }
        let relations = index
            .parent_of(node.id)
            .map(|parent| SemanticRelation {
                kind: name("semantic.contained_by"),
                source: reference.clone(),
                target: widget_ref(asset, parent),
                label: None,
            })
            .into_iter()
            .collect();
        let affordances = crate::discovery::schema()
            .operations
            .into_iter()
            .filter(|op| match op.action.operation.as_str() {
                "ui.widget_delete"
                | "ui.widget_clone"
                | "ui.widget_duplicate"
                | "ui.widget_reorder"
                | "ui.widget_reparent"
                | "ui.layout_set" => node.id != document.root,
                "ui.widget_create" | "ui.widget_paste" => {
                    document.default_slot(node.id, &registry).is_ok()
                }
                "ui.widget_replace_content" => {
                    matches!(
                        registry.descriptor(&node.tag).map(|d| d.child_policy),
                        Some(
                            eui::WidgetChildPolicy::Single | eui::WidgetChildPolicy::OptionalSingle
                        )
                    ) && registry.layout_descriptor(&node.tag).map(|d| d.child_slot)
                        == Some(eui::declarative::SlotParentKind::None)
                }
                "ui.resource_instance_create" => {
                    node.resource_instance.is_none()
                        && document.default_slot(node.id, &registry).is_ok()
                }
                "ui.resource_instance_rebind"
                | "ui.constructor_property_set"
                | "ui.slot_content_attach" => node.resource_instance.is_some(),
                "ui.public_slot_declare" => {
                    node.resource_instance.is_none()
                        && registry.descriptor(&node.tag).is_some_and(|d| {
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
                "ui.slot_content_detach" => index
                    .parent_of(node.id)
                    .is_some_and(|id| document.nodes[&id].resource_instance.is_some()),
                "ui.binding_set" => node.resource_instance.is_none(),
                _ => true,
            })
            .map(|op| op.action)
            .collect();
        snapshot.nodes.push(SemanticNode {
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
        });
    }
    if document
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
                document,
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
                crate::discovery::schema()
                    .operations
                    .into_iter()
                    .filter(|o| o.action.operation.as_str() == "behavior.extract_shared")
                    .map(|o| o.action),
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
    if let Some(attachment) = &document.attachment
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
pub(super) fn snapshot_with_attachment_source(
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
pub(super) fn project_resource_sources(
    adapter: &UiProjectAdapter,
    asset: AssetId,
    document: &mut LayoutDocument,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    cell_project::validate_domain_request(&crate::discovery::schema(), request)?;
    validate_ref(asset, document, &request.target)?;
    resource_actions::project_sources(adapter, document, request)
}

pub(super) fn apply(
    adapter: &UiProjectAdapter,
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    request: &SemanticActionRequest,
) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
    apply_with_sources(adapter, asset, bytes, revision, request, None)
}
pub(super) fn apply_with_sources(
    adapter: &UiProjectAdapter,
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    request: &SemanticActionRequest,
    sources: Option<&cell_project::ProjectDomainDescriptors>,
) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
    apply_with_allocation(adapter, asset, bytes, revision, request, sources, None)
}

pub(super) fn apply_with_allocation(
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
        crate::owning_working::is_structure_operation(request.operation.as_str())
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
            let slot = if replacing {
                StoredSlot::Content {}
            } else if request.arguments.contains_key(&name("ui.slot")) {
                argument_slot(request)?
            } else {
                document
                    .default_slot(target, &registry)
                    .map_err(adapter_error)?
            };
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
fn confirmed_widget_id(
    asset: AssetId,
    request: &SemanticActionRequest,
    role: &str,
) -> crate::UiNodeId {
    cell_id::NamespacedIdGenerator::new(*request.request_id.as_raw()).derive(format!(
        "ui/confirmed-widget/1/{asset}/{}/{}/{role}",
        request
            .expected_revision
            .expect("validated author revision"),
        request.operation,
    ))
}
pub(super) fn default_widget_text(tag: &str) -> &'static str {
    match tag {
        "Button" => "按钮",
        "Label" => "标签",
        "Typography" => "段落文本",
        "MathFormula" => "y=ax^2+bx+c",
        _ => "",
    }
}
fn unique_author_name(document: &LayoutDocument, base: &str, reserved: Option<&str>) -> String {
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

fn index(request: &SemanticActionRequest) -> Result<usize, ProjectCommandError> {
    usize::try_from(argument_integer(request, "ui.index")?)
        .map_err(|_| invalid("index must be nonnegative"))
}
fn argument_slot(request: &SemanticActionRequest) -> Result<StoredSlot, ProjectCommandError> {
    serde_json::from_value(semantic_json(argument(request, "ui.slot")?)?).map_err(adapter_error)
}

fn apply_property(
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

fn parse_property_edits(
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

pub(super) fn duplicate_with_identities(
    adapter: &UiProjectAdapter,
    destination: AssetId,
    bytes: &[u8],
    identities: &cell_project::ProjectDocumentIdentityMap,
) -> Result<Vec<u8>, ProjectCommandError> {
    duplicate_with_sources(adapter, destination, bytes, identities, None)
}
pub(super) fn duplicate_with_sources(
    adapter: &UiProjectAdapter,
    destination: AssetId,
    bytes: &[u8],
    identities: &cell_project::ProjectDocumentIdentityMap,
    sources: Option<&cell_project::ProjectDomainDescriptors>,
) -> Result<Vec<u8>, ProjectCommandError> {
    let mut document = adapter.decode_layout(bytes)?;
    let ids = cell_id::NamespacedIdGenerator::new(*destination.as_raw());
    let mapping: BTreeMap<NodeId, NodeId> = document
        .nodes
        .keys()
        .map(|id| (*id, ids.derive(format!("ui/copy/{id}"))))
        .collect();
    if let Some(attachment) = document.attachment.take() {
        use blueprint_definition::BehaviorSource;
        let curve_namespace = match &attachment.source {
            BehaviorSource::Inline { .. } => Some(destination.into_raw()),
            BehaviorSource::Shared { resource, .. } => identities
                .assets
                .get(&resource.asset)
                .map(|asset| asset.into_raw()),
        };
        let slot_id = blueprint_definition::copied_behavior_identity(
            destination.into_raw(),
            "slot",
            attachment.slot_id,
        );
        let (source, slot) = match attachment.source {
            BehaviorSource::Inline { definition } => {
                let map = blueprint_definition::BehaviorIdentityMap::for_namespace(
                    destination.into_raw(),
                    &definition,
                )
                .map_err(adapter_error)?;
                let remapped = blueprint_editor::behavior::remap_embedded_behavior_with_sources(
                    &blueprint_definition::EmbeddedBehavior {
                        definition: *definition,
                        slot: attachment.slot,
                    },
                    &map,
                    identities,
                    |r| remap_resource(r, identities),
                    |t| {
                        Ok(crate::behavior::UiBehaviorTarget::Widget {
                            node: *mapping
                                .get(&t.node())
                                .ok_or_else(|| invalid("UI attachment target outside owner"))?,
                        })
                    },
                )?;
                (
                    BehaviorSource::Inline {
                        definition: Box::new(remapped.definition),
                    },
                    remapped.slot,
                )
            }
            BehaviorSource::Shared {
                resource,
                definition,
            } => {
                let original = blueprint_definition::BehaviorAttachment {
                    slot_id: attachment.slot_id,
                    source: BehaviorSource::Shared {
                        resource,
                        definition,
                    },
                    slot: attachment.slot,
                };
                let remapped = if let Some(sources) = sources {
                    let source =
                        blueprint_editor::attachment_resolution::resolve_attachment_definition(
                            &original,
                            sources,
                            Clone::clone,
                        )?;
                    blueprint_editor::attachment_resolution::remap_shared_attachment_with_definition(&original,&source.definition,destination.into_raw(),identities,|r|r.asset,|r|remap_resource(r,identities),|t|Ok(crate::behavior::UiBehaviorTarget::Widget {node:*mapping.get(&t.node()).ok_or_else(||invalid("UI attachment target outside owner"))?}))?
                } else {
                    blueprint_editor::attachment_resolution::remap_shared_attachment(
                        &original,
                        destination.into_raw(),
                        identities,
                        |r| r.asset,
                        |r| remap_resource(r, identities),
                        |t| {
                            Ok(crate::behavior::UiBehaviorTarget::Widget {
                                node: *mapping
                                    .get(&t.node())
                                    .ok_or_else(|| invalid("UI attachment target outside owner"))?,
                            })
                        },
                    )?
                };
                (remapped.source, remapped.slot)
            }
        };
        document.attachment = Some(blueprint_definition::BehaviorAttachment {
            slot_id,
            source,
            slot,
        });
        for curve in &mut document.plot_curves {
            curve.id = ids.derive(format!("ui/copy/plot-series/{}", curve.id));
            curve.target = *mapping
                .get(&curve.target)
                .ok_or_else(|| invalid("Plot target outside copied owner"))?;
            curve.behavior_slot = slot_id;
            if let Some(namespace) = curve_namespace {
                use blueprint_definition::copied_behavior_identity as remap;
                curve.definition = remap(namespace, "definition", curve.definition);
                curve.function = remap(namespace, "export", curve.function);
                curve.x = remap(namespace, "port", curve.x);
                curve.y = remap(namespace, "port", curve.y);
                curve.valid = curve.valid.map(|id| remap(namespace, "port", id));
                curve.parameters = curve
                    .parameters
                    .iter()
                    .map(|(port, variable)| {
                        (
                            remap(namespace, "port", *port),
                            remap(namespace, "variable", *variable),
                        )
                    })
                    .collect();
            }
        }
    }
    let slot_mapping: BTreeMap<_, _> = document
        .public_slots
        .keys()
        .map(|id| (*id, ids.derive(format!("ui/copy/public-slot/{id}"))))
        .collect();
    document.public_slots = document
        .public_slots
        .into_values()
        .map(|mut slot| {
            slot.id = slot_mapping[&slot.id];
            slot.target = mapping[&slot.target];
            (slot.id, slot)
        })
        .collect();
    document.root = mapping[&document.root];
    document.nodes = document
        .nodes
        .into_values()
        .map(|mut node| {
            node.id = mapping[&node.id];
            for link in &mut node.children {
                link.child = mapping[&link.child];
            }
            if let Some(instance) = &mut node.resource_instance {
                let original_reference = instance.resource.clone();
                let original = instance.resource.asset;
                let destination_asset = identities.assets.get(&original).copied();
                instance.instance = ids.derive(format!("ui/copy/instance/{}", instance.instance));
                instance.resource = remap_resource(&instance.resource, identities)?;
                let mut properties = BTreeMap::new();
                for (_, mut property) in std::mem::take(&mut instance.properties) {
                    let old_signature = property.signature.clone();
                    if old_signature.declaration_source.is_none() {
                        return Err(invalid(
                            "constructor copy lacks declaration-source identity proof",
                        ));
                    }
                    let declaration = old_signature.declaration_source.unwrap();
                    if let (Some(sources), Some(destination_source)) = (
                        sources,
                        identities.assets.get(&AssetId::from_raw(declaration.asset)),
                    ) {
                        let body = if let Some(pin) = original_reference.pinned_revision {
                            sources.get(original, Some(pin)).map(|d| d.bytes.as_ref())
                        } else {
                            sources.get_author(original).map(|d| d.bytes.as_ref())
                        }
                        .ok_or_else(|| {
                            invalid("constructor exact endpoint source proof missing")
                        })?;
                        let project = sources
                            .project()
                            .ok_or_else(|| invalid("constructor copy source Project missing"))?;
                        let (definition, origin) =
                            blueprint_editor::public_interface::resolve_endpoint_definition(
                                body,
                                project.into_raw(),
                                original,
                                sources,
                            )?
                            .map_err(|_| invalid("constructor source closure is incomplete"))?;
                        if definition.id != declaration.definition
                            || origin.asset != declaration.asset
                        {
                            return Err(invalid(
                                "constructor declaration proof differs from actual source",
                            ));
                        }
                        blueprint_editor::attachment_resolution::remap_literal_with_sources(
                            &mut property.value,
                            &definition,
                            destination_source.into_raw(),
                            identities,
                        )?;
                    } else {
                        blueprint_editor::public_interface::remap_public_value(
                            &mut property.value,
                            &old_signature,
                            identities,
                        )?;
                    }
                    blueprint_editor::public_interface::remap_public_signature(
                        &mut property.signature,
                        identities,
                    )?;
                    properties.insert(property.signature.qualified.export, property);
                }
                instance.properties = properties;
                if let Some(destination) = destination_asset {
                    let target_ids = cell_id::NamespacedIdGenerator::new(*destination.as_raw());
                    for link in &mut node.children {
                        if let Some(slot) = link.public_slot {
                            link.public_slot =
                                Some(target_ids.derive(format!("ui/copy/public-slot/{slot}")));
                        }
                    }
                }
            }
            Ok((node.id, node))
        })
        .collect::<Result<_, ProjectCommandError>>()?;
    adapter.encode_layout(&document)
}
fn remap_resource(
    reference: &crate::behavior::UiBehaviorResource,
    identities: &cell_project::ProjectDocumentIdentityMap,
) -> Result<crate::behavior::UiBehaviorResource, ProjectCommandError> {
    let remapped = identities.remap(cell_project::ImportAssetIdentity {
        asset: reference.asset,
        revision: reference.pinned_revision,
    })?;
    Ok(crate::behavior::UiBehaviorResource {
        asset: remapped.asset,
        pinned_revision: remapped.revision,
        expected_kind: reference.expected_kind.clone(),
    })
}

// JSON field names are encoded as list pairs when they are arbitrary user keys.
// Typed Slot fields themselves use valid semantic identifiers and retain their shape.
pub(super) fn json_semantic(
    value: serde_json::Value,
) -> Result<SemanticValue, ProjectCommandError> {
    use serde_json::Value;
    Ok(match value {
        Value::Null => SemanticValue::Null,
        Value::Bool(v) => SemanticValue::Bool(v),
        Value::Number(v) => match v.as_i64() {
            Some(value) => SemanticValue::Integer(value),
            None => SemanticValue::Number(v.as_f64().ok_or_else(|| invalid("invalid number"))?),
        },
        Value::String(v) => SemanticValue::Text(v),
        Value::Array(v) => {
            SemanticValue::List(v.into_iter().map(json_semantic).collect::<Result<_, _>>()?)
        }
        Value::Object(v) => SemanticValue::List(
            v.into_iter()
                .map(|(k, v)| {
                    Ok(SemanticValue::List(vec![
                        SemanticValue::Text(k),
                        json_semantic(v)?,
                    ]))
                })
                .collect::<Result<_, ProjectCommandError>>()?,
        ),
    })
}
pub(super) fn typed_semantic(
    value: serde_json::Value,
) -> Result<SemanticValue, ProjectCommandError> {
    match value {
        serde_json::Value::Number(ref value) if value.is_i64() => Ok(SemanticValue::Integer(
            value.as_i64().expect("integer number"),
        )),
        serde_json::Value::Object(v)
            if v.keys()
                .any(|key| SemanticName::new(format!("ui.{key}")).is_err()) =>
        {
            let entries = v
                .into_iter()
                .map(|(key, value)| {
                    Ok(SemanticValue::Object(BTreeMap::from([
                        (name("ui.key"), SemanticValue::Text(key)),
                        (name("ui.value"), typed_semantic(value)?),
                    ])))
                })
                .collect::<Result<Vec<_>, ProjectCommandError>>()?;
            Ok(SemanticValue::Object(BTreeMap::from([(
                name("ui.map_entries"),
                SemanticValue::List(entries),
            )])))
        }
        serde_json::Value::Object(v) => Ok(SemanticValue::Object(
            v.into_iter()
                .map(|(k, v)| {
                    Ok((
                        SemanticName::new(format!("ui.{k}")).map_err(adapter_error)?,
                        typed_semantic(v)?,
                    ))
                })
                .collect::<Result<_, ProjectCommandError>>()?,
        )),
        serde_json::Value::Array(v) => Ok(SemanticValue::List(
            v.into_iter()
                .map(typed_semantic)
                .collect::<Result<_, _>>()?,
        )),
        v => json_semantic(v),
    }
}
pub(super) fn semantic_json(
    value: &SemanticValue,
) -> Result<serde_json::Value, ProjectCommandError> {
    if let SemanticValue::Object(fields) = value
        && let Some(SemanticValue::List(entries)) = fields.get(&name("ui.map_entries"))
    {
        if fields.len() != 1 || entries.len() > 4096 {
            return Err(invalid(
                "typed map entries exceed budget or include unknown fields",
            ));
        }
        let mut object = serde_json::Map::new();
        for entry in entries {
            let SemanticValue::Object(fields) = entry else {
                return Err(invalid("typed map entry must be an object"));
            };
            let Some(SemanticValue::Text(key)) = fields.get(&name("ui.key")) else {
                return Err(invalid("typed map key must be text"));
            };
            if fields.len() != 2 || key.len() > 1024 {
                return Err(invalid("typed map entry fields invalid"));
            }
            let value = fields
                .get(&name("ui.value"))
                .ok_or_else(|| invalid("typed map value missing"))?;
            if object.insert(key.clone(), semantic_json(value)?).is_some() {
                return Err(invalid("duplicate typed map key"));
            }
        }
        return Ok(serde_json::Value::Object(object));
    }
    Ok(match value {
        SemanticValue::Null => serde_json::Value::Null,
        SemanticValue::Bool(v) => (*v).into(),
        SemanticValue::Text(v) => v.clone().into(),
        SemanticValue::Integer(v) => (*v).into(),
        SemanticValue::Number(v) => serde_json::Number::from_f64(*v)
            .ok_or_else(|| invalid("nonfinite Slot number"))?
            .into(),
        SemanticValue::List(v) => {
            serde_json::Value::Array(v.iter().map(semantic_json).collect::<Result<_, _>>()?)
        }
        SemanticValue::Object(v) => serde_json::Value::Object(
            v.iter()
                .map(|(k, v)| {
                    Ok((
                        k.as_str()
                            .strip_prefix("ui.")
                            .ok_or_else(|| invalid("Slot object keys must use the ui. namespace"))?
                            .to_owned(),
                        semantic_json(v)?,
                    ))
                })
                .collect::<Result<_, ProjectCommandError>>()?,
        ),
        _ => return Err(invalid("Slot cannot contain references or opaque values")),
    })
}

fn readonly_property(key: &str, value: SemanticValue) -> (SemanticName, SemanticProperty) {
    let (key, mut property) = property(key, value);
    property.mutable = false;
    (key, property)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    fn value(v: serde_json::Value) -> SemanticValue {
        match v {
            serde_json::Value::Object(v) => SemanticValue::Object(
                v.into_iter()
                    .map(|(k, v)| (name(&format!("ui.{k}")), value(v)))
                    .collect(),
            ),
            serde_json::Value::Array(v) => SemanticValue::List(v.into_iter().map(value).collect()),
            v => json_semantic(v).unwrap(),
        }
    }
    fn request(
        asset: AssetId,
        id: NodeId,
        op: &str,
        args: Vec<(&str, SemanticValue)>,
    ) -> SemanticActionRequest {
        SemanticActionRequest {
            request_id: SequenceIdGenerator::new(900).generate(),
            target: widget_ref(asset, id),
            operation: name(op),
            arguments: args.into_iter().map(|(k, v)| (name(k), v)).collect(),
            expected_revision: Some(0),
            dry_run: false,
        }
    }
    fn fixture() -> (UiProjectAdapter, AssetId, LayoutDocument, NodeId) {
        let adapter = UiProjectAdapter::new();
        let asset = SequenceIdGenerator::new(70).generate();
        let mut doc = adapter
            .decode_layout(&adapter.create_layout_document(asset).unwrap())
            .unwrap();
        let node = UiLayoutNode::new("Button");
        let child = node.id;
        doc.add_node(
            doc.root,
            0,
            node,
            eui::OverlaySlot::default().into_stored(),
            &cell_ui_eui::author_registry(),
            LayoutBudget::default(),
        )
        .unwrap();
        (adapter, asset, doc, child)
    }

    #[test]
    fn new_layout_documents_use_overlay_root_and_overlay_slots() {
        let adapter = UiProjectAdapter::new();
        let asset = SequenceIdGenerator::new(69).generate();
        let document = adapter
            .decode_layout(&adapter.create_layout_document(asset).unwrap())
            .unwrap();
        assert_eq!(document.nodes[&document.root].tag, "OverlayPanel");
        assert!(document.nodes[&document.root].children.is_empty());
        assert!(matches!(
            document.default_slot(document.root, &cell_ui_eui::author_registry()),
            Ok(StoredSlot::Overlay { .. })
        ));
    }
    #[test]
    fn removing_grid_cell_size_override_revalidates_percent_children_atomically() {
        use crate::layout_document::StoredLength;
        let (adapter, asset, mut doc, child) = fixture();
        doc.nodes.get_mut(&doc.root).unwrap().tag = "GridPanel".into();
        doc.nodes
            .get_mut(&doc.root)
            .unwrap()
            .attributes
            .insert("cell-size".into(), "120 80".into());
        doc.nodes.get_mut(&doc.root).unwrap().children[0].slot = StoredSlot::grid(0, 0);
        let remove = request(
            asset,
            doc.root,
            "ui.property_set",
            vec![
                (
                    "ui.property_name",
                    SemanticValue::Text("attribute.cell-size".into()),
                ),
                ("ui.property_value", SemanticValue::Null),
            ],
        );
        let bytes = adapter.encode_layout(&doc).unwrap();
        let removed = adapter.apply_action(asset, &bytes, 0, &remove).unwrap();
        assert!(
            !adapter.decode_layout(&removed.bytes).unwrap().nodes[&doc.root]
                .attributes
                .contains_key("cell-size")
        );
        assert!(!removed.diff.changes.is_empty());
        let mut slot = StoredSlot::grid(0, 0);
        if let StoredSlot::Grid { item, .. } = &mut slot {
            item.width = StoredLength::Percent(0.5);
        }
        doc.set_layout(child, slot, &Default::default(), Default::default())
            .unwrap();
        let bytes = adapter.encode_layout(&doc).unwrap();
        assert!(adapter.apply_action(asset, &bytes, 0, &remove).is_err());
        assert_eq!(adapter.encode_layout(&doc).unwrap(), bytes);
        let mut wrong_revision = remove;
        wrong_revision.expected_revision = Some(1);
        assert!(
            adapter
                .apply_action(asset, &bytes, 0, &wrong_revision)
                .is_err()
        );
    }
    #[test]
    fn layout_transaction_projects_every_slot_and_requires_revision_and_identity() {
        let (adapter, asset, doc, child) = fixture();
        let bytes = adapter.encode_layout(&doc).unwrap();
        let mut slot = *doc.layout(child).unwrap();
        if let StoredSlot::Overlay {
            ref mut horizontal,
            ref mut item,
            ..
        } = slot
        {
            *horizontal = crate::layout_document::StoredAlign::Center;
            item.width = crate::layout_document::StoredLength::Pixels(83.5);
        }
        let mut action = request(
            asset,
            child,
            "ui.layout_set",
            vec![("ui.slot", value(serde_json::to_value(slot).unwrap()))],
        );
        let applied = adapter.apply_action(asset, &bytes, 0, &action).unwrap();
        assert_eq!(
            adapter.decode_layout(&applied.bytes).unwrap().layout(child),
            Some(&slot)
        );
        assert!(!applied.diff.changes.is_empty());
        assert!(!applied.reverse_diff.changes.is_empty());
        assert!(adapter.validate_document(&applied.bytes).is_ok());
        assert!(adapter.validate_commit(&applied.bytes).is_ok());
        action.expected_revision = None;
        assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
        action.expected_revision = Some(0);
        action.target.kind = name("scene.entity");
        assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
        assert_eq!(adapter.encode_layout(&doc).unwrap(), bytes);
    }
    #[test]
    fn current_property_bypass_and_invalid_visual_value_are_atomic() {
        let (adapter, asset, doc, child) = fixture();
        let bytes = adapter.encode_layout(&doc).unwrap();
        for (key, v) in [
            ("attribute.slot-width", "25px"),
            ("attribute.width", "25"),
            ("attribute.font-size", "broken"),
        ] {
            let action = request(
                asset,
                child,
                "ui.property_set",
                vec![
                    ("ui.property_name", SemanticValue::Text(key.into())),
                    ("ui.property_value", SemanticValue::Text(v.into())),
                ],
            );
            assert!(
                adapter.apply_action(asset, &bytes, 0, &action).is_err(),
                "{key}"
            );
        }
        assert_eq!(adapter.encode_layout(&doc).unwrap(), bytes);
    }
    #[test]
    fn text_input_size_and_functional_properties_use_atomic_author_commands() {
        let (adapter, asset, mut doc, child) = fixture();
        doc.nodes.get_mut(&child).unwrap().tag = "TextInput".into();
        let bytes = adapter.encode_layout(&doc).unwrap();
        let set = |key: &str, value: &str| {
            request(
                asset,
                child,
                "ui.property_set",
                vec![
                    (
                        "ui.property_name",
                        SemanticValue::Text(format!("attribute.{key}")),
                    ),
                    ("ui.property_value", SemanticValue::Text(value.into())),
                ],
            )
        };
        let applied = adapter
            .apply_action(asset, &bytes, 0, &set("size", "large"))
            .unwrap();
        let reopened = adapter.decode_layout(&applied.bytes).unwrap();
        assert_eq!(
            reopened.nodes[&child]
                .attributes
                .get("size")
                .map(String::as_str),
            Some("large")
        );
        assert!(!applied.diff.changes.is_empty());
        assert!(adapter.validate_commit(&applied.bytes).is_ok());
        for (key, value) in [
            ("size", "100 20"),
            ("size", "huge"),
            ("max-length", "-1"),
            ("variant", "flat"),
            ("status", "success"),
            ("allow-clear", "yes"),
            ("width", "25"),
            ("height", "25"),
        ] {
            assert!(
                adapter
                    .apply_action(asset, &bytes, 0, &set(key, value))
                    .is_err(),
                "{key}={value}"
            );
        }
        assert_eq!(adapter.encode_layout(&doc).unwrap(), bytes);
        doc.nodes.get_mut(&child).unwrap().tag = "Button".into();
        let button_bytes = adapter.encode_layout(&doc).unwrap();
        assert!(
            adapter
                .apply_action(asset, &button_bytes, 0, &set("size", "large"))
                .is_err(),
            "other tags retain the established geometry-bypass policy"
        );
    }

    #[cfg(feature = "time-picker")]
    #[test]
    fn time_picker_properties_are_atomic_and_survive_encode_reopen() {
        let (adapter, asset, mut doc, child) = fixture();
        doc.nodes.get_mut(&child).unwrap().tag = "TimePicker".into();
        let mut bytes = adapter.encode_layout(&doc).unwrap();
        let set = |key: &str, value: &str| {
            request(
                asset,
                child,
                "ui.property_set",
                vec![
                    (
                        "ui.property_name",
                        SemanticValue::Text(format!("attribute.{key}")),
                    ),
                    ("ui.property_value", SemanticValue::Text(value.into())),
                ],
            )
        };
        for (key, value) in [
            ("size", "large"),
            ("variant", "filled"),
            ("status", "warning"),
            ("value", "13:30:56"),
            ("format", "HH:mm"),
            ("minute-step", "15"),
            ("disabled-hours", "0,1,2"),
            ("need-confirm", "true"),
            ("input-read-only", "true"),
            ("placement", "top-right"),
        ] {
            let applied = adapter
                .apply_action(asset, &bytes, 0, &set(key, value))
                .unwrap();
            assert!(!applied.diff.changes.is_empty());
            bytes = applied.bytes;
            adapter.validate_commit(&bytes).unwrap();
            let reopened = adapter.decode_layout(&bytes).unwrap();
            assert_eq!(reopened.nodes[&child].attributes[key], value);
        }
        let saved = bytes.clone();
        for (key, value) in [
            ("size", "100 20"),
            ("variant", "flat"),
            ("status", "success"),
            ("value", "1::2"),
            ("value", "13:30:56:99"),
            ("format", "garbage"),
            ("need-confirm", "yes"),
            ("hour-step", "25"),
            ("minute-step", "0"),
            ("second-step", "1.5"),
            ("disabled-hours", "24"),
            ("disabled-minutes", "-1"),
            ("disabled-seconds", "60"),
            ("placement", "middle"),
            ("width", "25"),
            ("height", "25"),
        ] {
            assert!(
                adapter
                    .apply_action(asset, &saved, 0, &set(key, value))
                    .is_err(),
                "{key}={value}"
            );
            assert_eq!(
                adapter
                    .encode_layout(&adapter.decode_layout(&saved).unwrap())
                    .unwrap(),
                saved
            );
        }
        let reopened = adapter.decode_layout(&saved).unwrap();
        assert_eq!(reopened.nodes[&child].attributes["value"], "13:30:56");
        assert_eq!(reopened.nodes[&child].attributes["format"], "HH:mm");
    }

    #[cfg(all(
        feature = "memory-first-authoring",
        feature = "time-picker",
        not(target_arch = "wasm32")
    ))]
    #[test]
    fn time_picker_project_command_save_and_cold_reopen_preserve_author_properties() {
        use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
        use cell_project::*;
        use cell_storage::MemoryStorage;
        use std::sync::Arc;
        pollster::block_on(async {
            let (adapter, asset, mut doc, child) = fixture();
            doc.nodes.get_mut(&child).unwrap().tag = "TimePicker".into();
            let bytes = adapter.encode_layout(&doc).unwrap();
            let adapter = Arc::new(adapter);
            let mut ids = SequenceIdGenerator::new(88_000_000);
            let principal = PrincipalContext::new(ids.generate());
            let mut catalog =
                db::ResourceCatalog::new(ids.generate(), "TimePicker author acceptance");
            let scope = db::project_scope(&catalog).unwrap();
            for capability in ["asset.view", "project.domain.edit", "project.domain.commit"] {
                catalog
                    .policies
                    .insert(PolicyRule::new(
                        ids.generate(),
                        SubjectSelector::Principal(principal.principal()),
                        capability.parse().unwrap(),
                        scope.clone(),
                        Effect::Allow,
                    ))
                    .unwrap();
            }
            let now = chrono::Utc::now();
            catalog.assets.insert(
                asset,
                db::AssetRecord {
                    id: asset,
                    kind: db::AssetKind::Custom("ui".into()),
                    path: db::AssetPath::new("Documents/TimePicker.ui").unwrap(),
                    display_name: "TimePicker".into(),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
            let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
            state.working_copies.insert(
                asset,
                ProjectWorkingCopy {
                    domain: adapter.domain().to_string(),
                    revision: 0,
                    dirty: false,
                    bytes: bytes.into(),
                },
            );
            let mut session = ProjectResourceSession::create(
                MemoryStorage::default(),
                state,
                ProjectAccessMode::Writable,
                ids,
                Default::default(),
            )
            .await
            .unwrap();
            session.register_domain_adapter(adapter.clone()).unwrap();
            let edits = [
                ("size", "large"),
                ("variant", "underlined"),
                ("status", "warning"),
                ("value", "13:30:56"),
                ("format", "HH:mm"),
                ("minute-step", "15"),
                ("disabled-hours", "0,1,2"),
                ("placement", "top-right"),
            ];
            for (key, value) in edits {
                let mut semantic = request(
                    asset,
                    child,
                    "ui.property_set",
                    vec![
                        (
                            "ui.property_name",
                            SemanticValue::Text(format!("attribute.{key}")),
                        ),
                        ("ui.property_value", SemanticValue::Text(value.into())),
                    ],
                );
                semantic.expected_revision = Some(session.state().working_copies[&asset].revision);
                let request = ProjectSessionEditRequest {
                    expected: session.edit_cursor(),
                    command: ProjectCommandRequest {
                        command_id: cell_id::SystemIdGenerator.generate(),
                        expected_revision: session.revision(),
                        principal: principal.clone(),
                        label: "修改 TimePicker 作者属性".into(),
                        merge_key: None,
                        dry_run: false,
                        command: ProjectCommand::ApplySemanticAction {
                            asset,
                            request: semantic,
                        },
                    },
                };
                let before = session.edit_cursor();
                let result = session.accept_in_session(&request).await;
                assert_eq!(
                    result.status,
                    ProjectSessionEditStatus::AcceptedInSession,
                    "{:?}",
                    result.diagnostics
                );
                assert_eq!(session.edit_cursor().seq, before.seq + 1);
            }
            let accepted = session.state().working_copies[&asset]
                .bytes
                .as_ref()
                .clone();
            let cursor = session.edit_cursor();
            let revision = session.revision();
            let mut semantic = request(
                asset,
                child,
                "ui.property_set",
                vec![
                    (
                        "ui.property_name",
                        SemanticValue::Text("attribute.minute-step".into()),
                    ),
                    ("ui.property_value", SemanticValue::Text("0".into())),
                ],
            );
            semantic.expected_revision = Some(session.state().working_copies[&asset].revision);
            let invalid = ProjectSessionEditRequest {
                expected: cursor,
                command: ProjectCommandRequest {
                    command_id: cell_id::SystemIdGenerator.generate(),
                    expected_revision: revision,
                    principal: principal.clone(),
                    label: "非法 TimePicker candidate".into(),
                    merge_key: None,
                    dry_run: false,
                    command: ProjectCommand::ApplySemanticAction {
                        asset,
                        request: semantic,
                    },
                },
            };
            let rejected = session.accept_in_session(&invalid).await;
            assert_ne!(rejected.status, ProjectSessionEditStatus::AcceptedInSession);
            assert_eq!(session.edit_cursor(), cursor);
            assert_eq!(session.revision(), revision);
            assert_eq!(
                session.state().working_copies[&asset].bytes.as_ref(),
                &accepted
            );
            let save = ProjectCommandRequest {
                command_id: cell_id::SystemIdGenerator.generate(),
                expected_revision: session.revision(),
                principal: principal.clone(),
                label: "保存 TimePicker".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::SaveAll,
            };
            let saved = session
                .save_all_in_session(&save, session.edit_cursor())
                .await;
            assert_eq!(
                saved.command.status,
                ProjectCommandStatus::Applied,
                "{:?}",
                saved.command.diagnostics
            );
            let mut reopened = ProjectResourceSession::open(
                session.into_storage(),
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(89_000_000),
                Default::default(),
            )
            .await
            .unwrap();
            reopened.register_domain_adapter(adapter.clone()).unwrap();
            let copy = &reopened.state().working_copies[&asset];
            assert!(!copy.dirty);
            assert_eq!(copy.bytes.as_ref(), &accepted);
            let document = adapter.decode_layout(&copy.bytes).unwrap();
            for (key, value) in edits {
                assert_eq!(document.nodes[&child].attributes[key], value);
            }
            assert_eq!(
                document.nodes.keys().collect::<Vec<_>>(),
                doc.nodes.keys().collect::<Vec<_>>()
            );
        });
    }

    #[test]
    fn copies_remap_identity_and_preserve_internal_slots() {
        let (adapter, asset, doc, _) = fixture();
        let bytes = adapter.encode_layout(&doc).unwrap();
        let destination = SequenceIdGenerator::new(99).generate();
        let copied = adapter
            .duplicate_document_with_identities(
                asset,
                destination,
                &bytes,
                &cell_project::ProjectDocumentIdentityMap {
                    assets: std::clone::Clone::clone(&BTreeMap::new()),
                    ..Default::default()
                },
            )
            .unwrap();
        let copy = adapter.decode_layout(&copied).unwrap();
        assert!(copy.nodes.keys().all(|id| !doc.nodes.contains_key(id)));
        assert_eq!(
            copy.nodes[&copy.root].children[0].slot,
            doc.nodes[&doc.root].children[0].slot
        );
        assert_eq!(
            copied,
            adapter
                .duplicate_document_with_identities(
                    asset,
                    destination,
                    &bytes,
                    &cell_project::ProjectDocumentIdentityMap {
                        assets: std::clone::Clone::clone(&BTreeMap::new()),
                        ..Default::default()
                    }
                )
                .unwrap()
        );
    }
    #[test]
    fn default_names_and_text_are_readable_unique_and_separate_from_identity() {
        let (adapter, asset, mut doc, _) = fixture();
        let mut identities = BTreeSet::new();
        for (revision, (kind, expected_name, expected_text, explicit)) in [
            ("Button", "button", "按钮", None),
            ("Button", "button_2", "按钮", None),
            ("Label", "label", "标签", None),
            ("Typography", "typography", "段落文本", None),
            ("TextInput", "textinput", "", None),
            ("Frame", "content", "", Some("content")),
            ("Frame", "frame", "", None),
        ]
        .into_iter()
        .enumerate()
        {
            let revision = revision as u64;
            let mut arguments = vec![("ui.widget_kind", SemanticValue::Text(kind.into()))];
            if let Some(explicit) = explicit {
                arguments.push(("ui.name", SemanticValue::Text(explicit.into())));
            }
            let mut action = request(asset, doc.root, "ui.widget_create", arguments);
            // 每次是新的已确认作者操作，不复用同一个 nonce 与旧作者 revision。
            action.request_id = SequenceIdGenerator::new(910 + u128::from(revision)).generate();
            action.expected_revision = Some(revision);
            let applied = adapter
                .apply_action(
                    asset,
                    &adapter.encode_layout(&doc).unwrap(),
                    revision,
                    &action,
                )
                .unwrap();
            let next = adapter.decode_layout(&applied.bytes).unwrap();
            let id = next.nodes[&next.root].children.last().unwrap().child;
            assert!(identities.insert(id));
            assert!(!doc.nodes.contains_key(&id));
            assert_eq!(next.nodes[&id].name, expected_name);
            assert_eq!(next.nodes[&id].text, expected_text);
            assert!(!expected_name.contains(&id.to_string()));
            if kind == "Frame" {
                let child = next.nodes[&id].children[0].child;
                assert_eq!(
                    next.nodes[&child].name,
                    if explicit.is_some() {
                        "content_2"
                    } else {
                        "content_3"
                    }
                );
            }
            doc = next;
        }
        let all_names: BTreeSet<_> = doc.nodes.values().map(|node| &node.name).collect();
        assert_eq!(all_names.len(), doc.nodes.len());
        let target = doc.nodes[&doc.root].children[1].child;
        let rename = request(
            asset,
            target,
            "ui.property_set",
            vec![
                ("ui.property_name", SemanticValue::Text("name".into())),
                ("ui.property_value", SemanticValue::Text("renamed".into())),
            ],
        );
        let renamed = adapter
            .apply_action(asset, &adapter.encode_layout(&doc).unwrap(), 0, &rename)
            .unwrap();
        let renamed = adapter.decode_layout(&renamed.bytes).unwrap();
        assert_eq!(renamed.nodes[&target].id, target);
        assert_eq!(renamed.nodes[&target].name, "renamed");
    }

    #[test]
    fn every_palette_tag_is_discoverable_and_creates_a_valid_document() {
        let (adapter, asset, doc, _) = fixture();
        let bytes = adapter.encode_layout(&doc).unwrap();
        let registry = cell_ui_eui::author_registry();
        let tags = crate::layout_document::author_widget_tags(&registry);
        assert!(!tags.iter().any(|tag| tag == "ApplicationLayerHost"));
        for expected in [
            "Frame",
            "Visibility",
            "SizeBox",
            "ScrollView",
            "Typography",
            "GridPanel",
            "UniformGridPanel",
            "WrapBox",
            "DockPanel",
        ] {
            assert!(tags.iter().any(|tag| tag == expected), "missing {expected}");
        }
        let schema = crate::discovery::schema();
        let allowed = &schema
            .operations
            .iter()
            .find(|op| op.action.operation.as_str() == "ui.widget_create")
            .unwrap()
            .action
            .parameters
            .iter()
            .find(|p| p.name.as_str() == "ui.widget_kind")
            .unwrap()
            .schema
            .allowed;
        for tag in tags {
            assert!(
                allowed.contains(&SemanticValue::Text(tag.clone())),
                "undiscoverable {tag}"
            );
            let action = request(
                asset,
                doc.root,
                "ui.widget_create",
                vec![("ui.widget_kind", SemanticValue::Text(tag.clone()))],
            );
            let result = adapter
                .apply_action(asset, &bytes, 0, &action)
                .unwrap_or_else(|error| panic!("{tag}: {error:?}"));
            let created = adapter.decode_layout(&result.bytes).unwrap();
            let id = created.nodes[&doc.root].children.last().unwrap().child;
            assert_eq!(created.nodes[&id].tag, tag);
            if registry.descriptor(&tag).unwrap().child_policy
                == eui::declarative::WidgetChildPolicy::Single
            {
                assert_eq!(created.nodes[&id].children.len(), 1);
                let link = &created.nodes[&id].children[0];
                assert_eq!(link.slot, StoredSlot::Content {});
                assert_eq!(created.nodes[&link.child].tag, "AnchorPanel");
            }
        }
        for alias in [
            "text_input",
            "hbox",
            "vbox",
            "anchor_panel",
            "overlay_panel",
            "panel",
        ] {
            assert!(allowed.contains(&SemanticValue::Text(alias.into())));
            assert!(crate::layout_document::author_widget_tag(&registry, alias).is_some());
        }
    }
    #[test]
    fn single_container_create_includes_content_and_failed_parent_keeps_bytes() {
        let (adapter, asset, doc, leaf) = fixture();
        let bytes = adapter.encode_layout(&doc).unwrap();
        for kind in ["frame", "visibility"] {
            let action = request(
                asset,
                doc.root,
                "ui.widget_create",
                vec![("ui.widget_kind", SemanticValue::Text(kind.into()))],
            );
            let applied = adapter.apply_action(asset, &bytes, 0, &action).unwrap();
            let result = adapter.decode_layout(&applied.bytes).unwrap();
            assert_eq!(result.nodes.len(), doc.nodes.len() + 2);
            let container = result.nodes[&doc.root].children.last().unwrap().child;
            let link = &result.nodes[&container].children[0];
            assert_eq!(link.slot, StoredSlot::Content {});
            assert_eq!(result.nodes[&link.child].tag, "AnchorPanel");
            assert!(!applied.diff.changes.is_empty());
            let mut invalid = action;
            invalid.target = widget_ref(asset, leaf);
            assert!(adapter.apply_action(asset, &bytes, 0, &invalid).is_err());
        }
        assert_eq!(adapter.encode_layout(&doc).unwrap(), bytes);
    }

    #[test]
    fn batch_layout_validates_every_reference_and_rejects_partial_edits() {
        let (adapter, asset, mut doc, first) = fixture();
        let second_node = UiLayoutNode::new("Button");
        let second = second_node.id;
        doc.add_node(
            doc.root,
            1,
            second_node,
            eui::OverlaySlot::default().into_stored(),
            &cell_ui_eui::author_registry(),
            LayoutBudget::default(),
        )
        .unwrap();
        let bytes = adapter.encode_layout(&doc).unwrap();
        let mut first_slot = *doc.layout(first).unwrap();
        let mut second_slot = *doc.layout(second).unwrap();
        if let StoredSlot::Anchor { item, .. } = &mut first_slot {
            item.width = crate::layout_document::StoredLength::Pixels(80.);
        }
        if let StoredSlot::Anchor { item, .. } = &mut second_slot {
            item.width = crate::layout_document::StoredLength::Pixels(120.);
        }
        let edit = |id, slot| {
            SemanticValue::Object(BTreeMap::from([
                (
                    name("ui.node"),
                    SemanticValue::Reference(Box::new(widget_ref(asset, id))),
                ),
                (
                    name("ui.slot"),
                    UiProjectAdapter::slot_value(&slot).unwrap(),
                ),
            ]))
        };
        let edits = vec![edit(first, first_slot), edit(second, second_slot)];
        let mut action = request(
            asset,
            first,
            "ui.layout_set",
            vec![("ui.edits", SemanticValue::List(edits.clone()))],
        );
        let applied = adapter.apply_action(asset, &bytes, 0, &action).unwrap();
        let after = adapter.decode_layout(&applied.bytes).unwrap();
        assert_eq!(after.layout(first), Some(&first_slot));
        assert_eq!(after.layout(second), Some(&second_slot));
        assert!(adapter.validate_commit(&applied.bytes).is_ok());
        action.arguments.insert(
            name("ui.slot"),
            UiProjectAdapter::slot_value(&first_slot).unwrap(),
        );
        assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
        action.arguments.remove(&name("ui.slot"));
        action.arguments.insert(
            name("ui.edits"),
            SemanticValue::List(vec![edits[0].clone(), edits[0].clone()]),
        );
        assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
        let mut foreign = edits[1].clone();
        if let SemanticValue::Object(fields) = &mut foreign {
            let SemanticValue::Reference(reference) = fields.get_mut(&name("ui.node")).unwrap()
            else {
                panic!()
            };
            reference.kind = name("scene.entity");
        }
        action.arguments.insert(
            name("ui.edits"),
            SemanticValue::List(vec![edits[0].clone(), foreign]),
        );
        assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
        let mut invalid = second_slot;
        if let StoredSlot::Overlay { item, .. } = &mut invalid {
            item.min[0] = -1.;
        }
        assert!(
            doc.set_layouts(
                vec![(first, first_slot), (second, invalid)],
                &cell_ui_eui::author_registry(),
                LayoutBudget::default()
            )
            .is_err()
        );
        assert_eq!(adapter.encode_layout(&doc).unwrap(), bytes);
        let delete = request(
            asset,
            first,
            "ui.widget_delete",
            vec![(
                "ui.nodes",
                SemanticValue::List(vec![
                    SemanticValue::Reference(Box::new(widget_ref(asset, first))),
                    SemanticValue::Reference(Box::new(widget_ref(asset, second))),
                ]),
            )],
        );
        let removed = adapter.apply_action(asset, &bytes, 0, &delete).unwrap();
        assert_eq!(
            adapter.decode_layout(&removed.bytes).unwrap().nodes.len(),
            1
        );
    }
    #[test]
    fn overlapping_batch_delete_removes_each_subtree_once_and_root_rejection_is_atomic() {
        let (adapter, asset, mut doc, child) = fixture();
        let node = UiLayoutNode::new("AnchorPanel");
        let parent = node.id;
        let registry = WidgetFactoryRegistry::new();
        doc.add_node(
            doc.root,
            1,
            node,
            eui::OverlaySlot::default().into_stored(),
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
        doc.reparent(
            child,
            parent,
            0,
            ReparentLayout::Reset,
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
        let bytes = adapter.encode_layout(&doc).unwrap();
        let nodes = |ids: &[NodeId]| {
            SemanticValue::List(
                ids.iter()
                    .map(|id| SemanticValue::Reference(Box::new(widget_ref(asset, *id))))
                    .collect(),
            )
        };
        let action = request(
            asset,
            child,
            "ui.widget_delete",
            vec![("ui.nodes", nodes(&[parent, child]))],
        );
        let applied = adapter.apply_action(asset, &bytes, 0, &action).unwrap();
        assert_eq!(
            adapter.decode_layout(&applied.bytes).unwrap().nodes.len(),
            1
        );
        let action = request(
            asset,
            child,
            "ui.widget_delete",
            vec![("ui.nodes", nodes(&[child, doc.root]))],
        );
        assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
        assert_eq!(adapter.encode_layout(&doc).unwrap(), bytes);
    }
}
