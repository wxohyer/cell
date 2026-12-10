//! UI 布局项目适配器门面：定义打开校验状态、LabelFontPatch 与适配器基础方法，并聚合快照校验、动作应用与复制转换子模块。

//! Current UI baseline Project integration.
use super::*;
use crate::layout_delta::{LayoutProperty, LayoutPropertyDelta, LayoutPropertyValue};
use crate::layout_document::EuiSlotExt;
#[cfg(test)]
use crate::layout_document::IntoStoredSlot;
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

/// 完整 Adapter opener 独占经过当前注册表检查的文档和引用，保留原字节借用。
/// 分页入口用同一次解析生成规范字节，之后执行同一套 Widget 校验。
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
        let budget = LayoutBudget::default();
        let document = LayoutDocument::decode_fields(raw, budget).map_err(adapter_error)?;
        Self::validate_document(adapter, owner, raw, document, budget)
    }

    /// The paged opener reconstructs the same typed schema and creates the raw
    /// canonical bytes in the same job. Both entry points use these rules.
    pub(super) fn validate_document(
        adapter: &UiProjectAdapter,
        owner: AssetId,
        raw: &'raw [u8],
        document: LayoutDocument,
        budget: LayoutBudget,
    ) -> Result<Self, ProjectCommandError> {
        let (references, rules) = with_document_registry(&document, |registry, local| {
            validate_current_document(&document, registry, budget, local)?;
            let references = super::resource_relations::references(&document);
            let rules = super::retained_open_proof::current_rules(adapter).filter(|rules| {
                rules.budget() == budget
                    && super::retained_open_proof::eligible(&document, registry, &references)
            });
            Ok::<_, ProjectCommandError>((references, rules))
        })?;
        Ok(Self {
            owner,
            raw,
            document,
            references,
            rules,
            budget,
        })
    }
    pub(super) fn canonical_bytes(&self) -> Result<Vec<u8>, ProjectCommandError> {
        crate::author_codec::encode_document(&self.document, self.budget.max_bytes)
            .map_err(adapter_error)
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

/// Borrow the prepared author catalog for closed local validation. Only a
/// complete registry can run opaque factories. Direct callers that have not
/// prepared a catalog construct the product recipe once for this operation.
pub(crate) fn with_document_registry<T>(
    document: &LayoutDocument,
    visit: impl FnOnce(&WidgetFactoryRegistry, bool) -> T,
) -> T {
    let local = |registry: &WidgetFactoryRegistry| {
        document.nodes.values().all(|node| {
            registry
                .authoring_contract(cell_ui_eui::lowering::render_tag(node))
                .is_some_and(|contract| contract.local)
        })
    };
    if !cell_ui_eui::authoring_catalog_ready() {
        let registry = cell_ui_eui::author_registry();
        return visit(&registry, local(&registry));
    }
    cell_ui_eui::with_author_registry(|catalog| {
        if local(catalog) {
            visit(catalog, true)
        } else {
            visit(&cell_ui_eui::author_registry(), false)
        }
    })
}

pub(crate) fn validate_current_document(
    document: &LayoutDocument,
    registry: &WidgetFactoryRegistry,
    budget: LayoutBudget,
    local: bool,
) -> Result<(), ProjectCommandError> {
    if document.schema_id != crate::layout_document::UI_SCHEMA_ID
        || document.schema_version != crate::layout_document::LAYOUT_DOCUMENT_SCHEMA_VERSION
    {
        return Err(invalid("unsupported UI schema"));
    }
    // On the closed local registration path, global validation is followed
    // by the same complete set of head and edge checks used by transitions.
    if local {
        #[cfg(test)]
        AUTHOR_BUILD_PASSES.with(|v| v.set(v.get() + 1));
        cell_ui::runtime::validate_structure(
            document.root,
            &document.nodes,
            &document.title,
            &document.stylesheet,
            budget,
        )
        .map_err(adapter_error)?;
        document
            .validate_composition(&registry)
            .map_err(adapter_error)?;
        document.validate_attachment().map_err(adapter_error)?;
        let index = document.build_index().map_err(adapter_error)?;
        let mut parts = vec![document.root];
        while let Some(root) = parts.pop() {
            let mut elements = 0;
            let mut stack = vec![(root, 0usize)];
            while let Some((id, depth)) = stack.pop() {
                let node = document
                    .node(id)
                    .ok_or_else(|| invalid("missing UI node"))?;
                let depth = depth + usize::from(!node.visible);
                elements += 1 + usize::from(!node.visible);
                if elements > budget.max_nodes || depth > budget.max_depth {
                    return Err(invalid("lowered UI part exceeds node or depth limit"));
                }
                if node.resource_instance.is_some() {
                    parts.extend(node.children.iter().map(|l| l.child));
                } else {
                    for link in &node.children {
                        let dock = usize::from(matches!(link.slot, StoredSlot::Dock { .. }));
                        elements += dock;
                        stack.push((link.child, depth + 1 + dock));
                    }
                }
            }
        }
        let styles = eui::StyleSheet::parse(&document.stylesheet).map_err(adapter_error)?;
        for n in document.nodes.values() {
            if !cell_ui_eui::lowering::validate_local_authoring(
                n,
                index
                    .parent_of(n.id)
                    .and_then(|parent| document.node(parent))
                    .filter(|p| p.resource_instance.is_none())
                    .and_then(|_| index.layout(n.id).copied()),
                &styles,
                &registry,
                |id| document.node(id),
            )
            .map_err(adapter_error)?
            {
                return Err(invalid("opening registration local validation changed"));
            }
        }
    } else {
        document
            .validate_tree(&registry, budget)
            .map_err(adapter_error)?;
        validate_build(document, registry)?;
    }
    Ok(())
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
    pub(crate) fn plot_creation_value(
        curve: &cell_ui::plot::PendingPlotCurve,
    ) -> Result<SemanticValue, ProjectCommandError> {
        curve.validate_values().map_err(invalid)?;
        let mut body = serde_json::to_value(curve).map_err(adapter_error)?;
        body.as_object_mut()
            .expect("typed Plot record")
            .remove("id");
        typed_semantic(body)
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
        let mut document = LayoutDocument::new("UI Document", root);
        let owner = asset.into_raw();
        let ids = cell_id::NamespacedIdGenerator::new(owner);
        document.attachment = Some(blueprint_editor::BehaviorAttachment::from_inline(
            ids.derive("behavior/default-slot"),
            blueprint_editor::behavior::deterministic_initial_behavior(owner),
        ));
        self.encode_layout(&document)
    }
    pub fn decode_layout(&self, bytes: &[u8]) -> Result<LayoutDocument, ProjectCommandError> {
        let budget = LayoutBudget::default();
        let document = LayoutDocument::decode_fields(bytes, budget).map_err(adapter_error)?;
        with_document_registry(&document, |registry, local| {
            validate_current_document(&document, registry, budget, local)
        })?;
        Ok(document)
    }
    /// Spatial Scene references name nodes of this exact UI document.
    pub fn validate_surface_targets(
        &self,
        document: &LayoutDocument,
        targets: impl IntoIterator<Item = NodeId>,
    ) -> Result<(), ProjectCommandError> {
        with_document_registry(document, |registry, _| {
            for target in targets {
                let node = document
                    .node(target)
                    .ok_or_else(|| invalid(format!("UI 表面引用的节点 {target} 不存在")))?;
                if !registry
                    .descriptor_ref(cell_ui_eui::lowering::render_tag(node))
                    .is_some_and(|descriptor| descriptor.supports_render_surface())
                {
                    return Err(invalid(format!("UI 节点 {target} 不支持表面输出")));
                }
            }
            Ok(())
        })
    }
    pub fn encode_layout(&self, document: &LayoutDocument) -> Result<Vec<u8>, ProjectCommandError> {
        let budget = LayoutBudget::default();
        with_document_registry(document, |registry, local| {
            validate_current_document(document, registry, budget, local)
        })?;
        crate::author_codec::encode_document(document, budget.max_bytes).map_err(adapter_error)
    }
}


#[path = "layout_adapter/apply_actions.rs"]
mod apply_actions;
#[path = "layout_adapter/duplicate_and_values.rs"]
mod duplicate_and_values;
#[path = "layout_adapter/snapshot_and_validate.rs"]
mod snapshot_and_validate;

pub(crate) use apply_actions::default_widget_text;
pub(super) use apply_actions::{apply, apply_with_allocation, apply_with_sources};
use apply_actions::{argument_slot, unique_author_name};
pub(super) use duplicate_and_values::{
    duplicate_with_identities, duplicate_with_sources, json_semantic, semantic_json, typed_semantic,
};
use duplicate_and_values::readonly_property;
pub(crate) use snapshot_and_validate::widget_row;
#[cfg(test)]
pub(super) use snapshot_and_validate::{cached_widget_snapshot, validate_build_with_stage};
pub(super) use snapshot_and_validate::{
    project_resource_sources, snapshot, snapshot_in, snapshot_with_attachment_source,
    validate_build,
};
use snapshot_and_validate::{semantic_attributes, validate_ref};

#[cfg(test)]
#[path = "layout_adapter/tests.rs"]
mod tests;
