use std::collections::{BTreeMap, BTreeSet};

use cell_project::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult, ProjectErrorCode,
};
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticIdentity, SemanticName, SemanticNode,
    SemanticOrigin, SemanticPath, SemanticProperty, SemanticRef, SemanticRelation,
    SemanticSnapshot, SemanticState, SemanticValue,
};
use db::{AssetId, AssetKind};
use serde::Serialize;

use crate::NodeId;

#[path = "layout_adapter.rs"]
mod layout_adapter;
pub use layout_adapter::LabelFontPatch;
#[path = "attachment_adapter.rs"]
mod attachment_adapter;
#[path = "domain_full.rs"]
pub(crate) mod domain_full;
#[cfg(test)]
#[path = "domain_full_oracle_tests.rs"]
mod domain_full_oracle_tests;
#[path = "font_edit_cache.rs"]
mod font_edit_cache;
#[path = "resource_relations.rs"]
mod resource_relations;
pub use font_edit_cache::FontEditStats;

pub(crate) fn query_projection_value(
    value: serde_json::Value,
) -> Result<SemanticValue, ProjectCommandError> {
    layout_adapter::json_semantic(value)
}

#[derive(Default)]
pub struct UiProjectAdapter {
    font_cache: font_edit_cache::FontEditCache,
}
impl UiProjectAdapter {
    fn current_snapshot_base(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let mut snapshot = layout_adapter::snapshot(asset, revision, &self.decode_layout(bytes)?)?;
        blueprint_editor::behavior::prune_behavior_snapshot_for_query(&mut snapshot);
        bound_ui_query_projections(&mut snapshot)?;
        Ok(snapshot)
    }
    pub(crate) fn owning_snapshot(
        asset: AssetId,
        document: &crate::layout_document::LayoutDocument,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        layout_adapter::snapshot(asset, 0, document)
    }
    pub fn new() -> Self {
        Self::default()
    }
    pub fn initial_root(asset: AssetId) -> NodeId {
        cell_id::NamespacedIdGenerator::new(*asset.as_raw()).derive("ui/document/root")
    }
}

impl ProjectDomainAdapter for UiProjectAdapter {
    fn persistence_descriptor(&self) -> Option<cell_project::ProjectDomainPersistenceDescriptor> {
        Some(cell_project::ProjectDomainPersistenceDescriptor {
            canonical_codec: crate::layout_document::UI_SCHEMA_ID,
            canonical_version: crate::layout_document::LAYOUT_DOCUMENT_SCHEMA_VERSION,
            working_schema: crate::blueprint_incremental::UI_EMBEDDED_BLUEPRINT_SCHEMA,
            delta_version: 1,
            operations: domain_full::OPERATIONS,
            max_body_bytes: 8 * 1024 * 1024,
            max_delta_bytes: crate::owning_working::MAX_PROPERTY_EFFECT_BYTES as u64,
            max_paired_diff_bytes: domain_full::MAX_PAIRED_DIFF_BYTES,
        })
    }
    fn canonical_image_bytes(
        &self,
        _asset: AssetId,
        bytes: &[u8],
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let document = self.decode_layout(bytes)?;
        domain_full::validate_profile(&document)?;
        self.encode_layout(&document)
    }
    fn initial_document_size_upper_bound(&self) -> Option<usize> {
        Some(64 * 1024)
    }
    fn working_state_open_upper_bound(
        &self,
        _asset: AssetId,
        bytes: &[u8],
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<Option<cell_project::ProjectDomainWorkingStateOpenUpperBound>, ProjectCommandError>
    {
        domain_full::working_open_upper(bytes, budget)
    }
    fn supports_full_action(&self, request: &SemanticActionRequest) -> bool {
        domain_full::OPERATIONS.contains(&request.operation.as_str())
    }
    fn requires_local_identity_allocation(&self, request: &SemanticActionRequest) -> bool {
        request.operation.as_str() == "ui.widget_create"
    }
    fn full_action_upper_bound(
        &self,
        _asset: AssetId,
        source: &dyn cell_project::ProjectDomainWorkingState,
        _revision: u64,
        request: &SemanticActionRequest,
        request_bytes: u64,
    ) -> Result<Option<cell_project::ProjectDomainFullActionUpperBound>, ProjectCommandError> {
        domain_full::upper_bound(source, request, request_bytes)
    }
    fn validate_persistent_action(
        &self,
        asset: AssetId,
        source: &dyn cell_project::ProjectDomainWorkingState,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<(), ProjectCommandError> {
        domain_full::validate_action(asset, source, revision, request)
    }
    fn validate_persisted_delta(
        &self,
        asset: AssetId,
        schema: &str,
        delta: &serde_json::Value,
    ) -> Result<&'static [&'static str], ProjectCommandError> {
        crate::owning_working::validate_persisted_ui_delta(asset, schema, delta)
    }
    fn supports_byte_noop_action(&self, request: &SemanticActionRequest) -> bool {
        matches!(
            request.operation.as_str(),
            "ui.property_set" | "ui.properties_set"
        )
    }

    fn supports_noop_action(&self, request: &SemanticActionRequest) -> bool {
        matches!(
            request.operation.as_str(),
            "ui.property_set" | "ui.properties_set"
        ) || request.operation.as_str() == "blueprint.property_set"
            || request.operation.as_str() == "blueprint.library_error_mode"
            || blueprint_editor::function_library::is_context_request(request)
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(crate::blueprint_incremental::UI_EMBEDDED_BLUEPRINT_SCHEMA)
    }
    fn supports_incremental_action(&self, request: &SemanticActionRequest) -> bool {
        if request.operation.as_str().starts_with("ui.")
            && !matches!(
                request.operation.as_str(),
                "ui.property_set" | "ui.properties_set"
            )
        {
            crate::owning_working::record_work(|s| {
                if request.operation.as_str() == "ui.binding_set" {
                    s.fallback_host_sensitive += 1;
                } else {
                    s.fallback_structural += 1;
                }
            });
        }
        matches!(
            request.operation.as_str(),
            "ui.property_set" | "ui.properties_set"
        ) || request.operation.as_str().starts_with("behavior.")
            || request.target.kind.as_str().starts_with("blueprint.")
    }
    fn open_working_state(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<
        Option<std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>>,
        ProjectCommandError,
    > {
        let document = self.decode_layout(bytes)?;
        let references = resource_relations::references(&document);
        crate::owning_working::UiOwningWorking::open(asset, bytes, document, references).map(Some)
    }
    fn required_capabilities_for_delta(
        &self,
        delta: &serde_json::Value,
    ) -> &'static [&'static str] {
        if delta.get("schema_id").and_then(serde_json::Value::as_str)
            == Some(crate::property_effect::UI_PROPERTY_EFFECT_SCHEMA)
            || delta.get("schema_id").and_then(serde_json::Value::as_str)
                == Some(crate::owning_working::PLOT_SAFE_BLUEPRINT_EFFECT_SCHEMA)
        {
            &[crate::property_effect::UI_AUTHOR_CAPABILITY]
        } else {
            &[]
        }
    }
    fn action_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        let current = resource_relations::action_source_requirements(
            self,
            asset,
            bytes,
            request,
            descriptors,
        )?;
        if current != cell_project::ProjectDomainRelationCheck::Complete {
            return Ok(current);
        }
        let doc = self.decode_layout(bytes)?;
        blueprint_editor::attachment_authoring::requested_attachment_source_requirements(
            request,
            descriptors,
            &crate::behavior::UiBehaviorHost {
                asset: Some(asset),
                document: &doc,
            },
            Clone::clone,
        )
    }
    fn query_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        resource_relations::validate(self, asset, bytes, descriptors)
    }
    fn query_snapshot_with_sources(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let mut snapshot = self.query_snapshot_with_project(project, asset, bytes, revision)?;
        let doc = self.decode_layout(bytes)?;
        for node in &mut snapshot.nodes {
            if let Ok(id) = reference_widget(&node.reference)
                && let Some(instance) = doc
                    .nodes
                    .get(&id)
                    .and_then(|n| n.resource_instance.as_ref())
            {
                node.properties.insert(
                    name("ui.resource_contract"),
                    SemanticProperty {
                        value: resource_relations::instance_contract(self, instance, descriptors)?,
                        mutable: false,
                        sensitive: false,
                    },
                );
            }
        }
        if let Some(attachment) = doc.attachment.as_ref().filter(|a| {
            matches!(
                a.source,
                blueprint_definition::BehaviorSource::Shared { .. }
            )
        }) {
            let resolved = blueprint_editor::attachment_resolution::resolve_attachment_definition(
                attachment,
                descriptors,
                Clone::clone,
            )?;
            let blueprint_definition::BehaviorSource::Shared { resource, .. } = &attachment.source
            else {
                unreachable!()
            };
            let (source_revision, source_hash) = if let Some(pin) = resource.pinned_revision {
                (
                    None,
                    descriptors
                        .get(resource.asset, Some(pin))
                        .map(|d| *d.hash.as_bytes()),
                )
            } else {
                let descriptor = descriptors.get_author(resource.asset);
                (
                    descriptor.map(|d| d.document_revision),
                    descriptor.map(|d| *d.hash.as_bytes()),
                )
            };
            crate::plot_authoring::enrich_catalog(
                &mut snapshot,
                asset,
                &doc,
                &resolved.definition,
                resolved.declaration_source,
                source_revision,
                source_hash,
            )?;
            let mut attached = blueprint_editor::attachment_authoring::shared_attachment_snapshot(
                asset.into_raw(),
                revision,
                doc.attachment.as_ref(),
                Some(
                    blueprint_editor::attachment_authoring::ResolvedAttachmentDefinition {
                        document: resolved.document,
                        definition: &resolved.definition,
                    },
                ),
                &crate::behavior::UiBehaviorHost {
                    asset: Some(asset),
                    document: &doc,
                },
            )?;
            if let Some(requirements) = &resolved.requirements {
                blueprint_editor::attachment_authoring::enrich_attachment_slot_requirements(
                    &mut attached,
                    asset.into_raw(),
                    attachment.slot_id,
                    requirements,
                );
            }
            blueprint_editor::attachment_authoring::enrich_attachment_slot_types(
                &mut attached,
                asset.into_raw(),
                attachment.slot_id,
                &resolved.definition,
            );
            blueprint_editor::behavior::prune_behavior_snapshot_for_query(&mut attached);
            snapshot.nodes.extend(attached.nodes);
            if let Some(declaration) = resolved.declaration_source {
                blueprint_editor::public_interface::enrich_attachment_public_interface_query(
                    &mut snapshot,
                    project.into_raw(),
                    asset.into_raw(),
                    attachment,
                    &resolved.definition,
                    declaration,
                );
            }
            if let Some(root) = snapshot
                .nodes
                .iter_mut()
                .find(|n| n.reference == widget_ref(asset, doc.root))
            {
                root.properties.insert(
                    name("ui.constructor_exports"),
                    SemanticProperty {
                        value: resource_relations::exports_value(
                            project,
                            asset,
                            &resolved.definition,
                            resolved.declaration_source,
                        )?,
                        mutable: false,
                        sensitive: false,
                    },
                );
            }
        }
        bound_ui_query_projections(&mut snapshot)?;
        snapshot.canonicalize();
        Ok(snapshot)
    }
    fn operation_schema(&self) -> Result<cell_project::ProjectDomainSchema, ProjectCommandError> {
        let mut schema = crate::discovery::schema();
        schema.operations.extend(
            blueprint_editor::attachment_authoring::attachment_operation_schema().operations,
        );
        for operation in &mut schema.operations {
            if operation.action.operation.as_str() == "behavior.event_handler_ensure" {
                for parameter in &mut operation.action.parameters {
                    if parameter.name.as_str() == "behavior.host_event" {
                        parameter.schema.allowed = crate::behavior::UI_HOST_EVENTS
                            .iter()
                            .map(|event| SemanticValue::Text((*event).into()))
                            .collect();
                    }
                }
            }
        }
        Ok(schema)
    }
    fn query_snapshot_with_project(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let mut snapshot = self.current_snapshot_base(asset, bytes, revision)?;
        {
            let document = self.decode_layout(bytes)?;
            if let Some(definition) = document
                .attachment
                .as_ref()
                .and_then(|a| a.source.inline_definition())
            {
                blueprint_editor::public_interface::enrich_attachment_public_interface_query(
                    &mut snapshot,
                    project.into_raw(),
                    asset.into_raw(),
                    document.attachment.as_ref().unwrap(),
                    definition,
                    blueprint_definition::DeclarationSource {
                        project: project.into_raw(),
                        asset: asset.into_raw(),
                        definition: definition.id,
                        pinned_revision: None,
                    },
                );
                let exports = resource_relations::exports_value(
                    project,
                    asset,
                    definition,
                    Some(blueprint_definition::DeclarationSource {
                        project: project.into_raw(),
                        asset: asset.into_raw(),
                        definition: definition.id,
                        pinned_revision: None,
                    }),
                )?;
                if let Some(root) = snapshot
                    .nodes
                    .iter_mut()
                    .find(|n| n.reference == widget_ref(asset, document.root))
                {
                    root.properties.insert(
                        name("ui.constructor_exports"),
                        SemanticProperty {
                            value: exports,
                            mutable: false,
                            sensitive: false,
                        },
                    );
                }
            }
        }
        bound_ui_query_projections(&mut snapshot)?;
        Ok(snapshot)
    }

    fn domain(&self) -> SemanticName {
        name("cell.ui")
    }

    fn supports(&self, kind: &AssetKind) -> bool {
        matches!(kind, AssetKind::Custom(value) if value == "ui")
    }

    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        self.create_layout_document(asset)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if request.operation.as_str().starts_with("behavior.")
            || request.target.kind.as_str().starts_with("blueprint.")
        {
            return self.apply_ui_attachment(asset, bytes, revision, request, &Default::default());
        }
        cell_project::validate_domain_request(&crate::discovery::schema(), request)?;
        if let Some(result) = self.try_font_edit(asset, bytes, revision, request)? {
            return Ok(result);
        }
        layout_adapter::apply(self, asset, bytes, revision, request)
    }
    fn apply_action_with_sources(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if request.operation.as_str().starts_with("behavior.")
            || request.target.kind.as_str().starts_with("blueprint.")
        {
            return self.apply_ui_attachment(asset, bytes, revision, request, descriptors);
        }
        cell_project::validate_domain_request(&crate::discovery::schema(), request)?;
        if let Some(result) = self.try_font_edit(asset, bytes, revision, request)? {
            return Ok(result);
        }
        layout_adapter::apply_with_sources(self, asset, bytes, revision, request, Some(descriptors))
    }
    fn apply_action_with_context(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
        context: &cell_project::ProjectDomainActionContext<'_>,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if context.asset() != asset || !self.supports(context.asset_kind()) {
            return Err(invalid("UI action context owner or kind differs"));
        }
        if request.operation.as_str().starts_with("behavior.")
            || request.target.kind.as_str().starts_with("blueprint.")
        {
            return self.apply_ui_attachment(asset, bytes, revision, request, descriptors);
        }
        cell_project::validate_domain_request(&crate::discovery::schema(), request)?;
        if context.allocated_identity().is_none() {
            if let Some(result) = self.try_font_edit(asset, bytes, revision, request)? {
                return Ok(result);
            }
        } else if request.operation.as_str() != "ui.widget_create" {
            return Err(invalid("UI allocation is only valid for widget_create"));
        }
        layout_adapter::apply_with_allocation(
            self,
            asset,
            bytes,
            revision,
            request,
            Some(descriptors),
            context.allocated_identity(),
        )
    }
    fn prepare_extraction(
        &self,
        context: &cell_project::ProjectDomainExtractionContext,
        input: cell_project::ProjectDomainExtractionInput<'_>,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainExtraction, ProjectCommandError> {
        self.extract_ui_attachment(context, input, descriptors)
    }

    fn duplicate_document_with_identities(
        &self,
        _source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        layout_adapter::duplicate_with_identities(self, destination, bytes, identities)
    }
    fn duplicate_document_with_sources(
        &self,
        _source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        layout_adapter::duplicate_with_sources(self, destination, bytes, identities, Some(sources))
    }
    fn prepare_package_document_with_sources(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "UI package rejects auxiliary roles",
            ));
        }
        self.duplicate_document_with_sources(
            source,
            context.identity.asset,
            bytes,
            identities,
            sources,
        )
    }
    fn prepare_package_document_with_identities(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "UI author package does not accept auxiliary blocks",
            ));
        }
        self.duplicate_document_with_identities(source, context.identity.asset, bytes, identities)
    }

    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        asset: AssetId,
        bytes: &[u8],
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        resource_relations::validate(self, asset, bytes, descriptors)
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<cell_project::ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(resource_relations::references(&self.decode_layout(bytes)?))
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if self.font_cache.validated(bytes) {
            return Ok(());
        }
        self.decode_layout(bytes).map(|_| ())
    }
    fn validate_commit(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.decode_layout(bytes).map(|_| ())
    }
}
fn bound_ui_query_projections(snapshot: &mut SemanticSnapshot) -> Result<(), ProjectCommandError> {
    for node in &mut snapshot.nodes {
        for (key, property) in &mut node.properties {
            if matches!(
                key.as_str(),
                "ui.resource_contract" | "ui.constructor_exports"
            ) {
                // These are operational contracts consumed by the constructor
                // form, not presentation caches. Never turn a valid ABI into
                // an apparently empty interface. Project still bounds each
                // complete response (including schema/node overhead).
                if serde_json::to_vec(&property.value)
                    .map_err(adapter_error)?
                    .len()
                    > cell_project::DOMAIN_QUERY_MAX_BYTES
                {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::BudgetExceeded,
                        "UI constructor contract exceeds the domain query byte budget",
                    ));
                }
            } else if matches!(
                key.as_str(),
                "behavior.attachment_record" | "ui.attachment" | "ui.resource_instance"
            ) {
                let size = serde_json::to_vec(&property.value)
                    .map_err(adapter_error)?
                    .len();
                if size > 16 * 1024 {
                    property.value = SemanticValue::Object(BTreeMap::from([
                        (name("ui.omitted"), SemanticValue::Bool(true)),
                        (name("ui.bytes"), SemanticValue::Integer(size as i64)),
                    ]));
                    property.mutable = false;
                }
            }
        }
    }
    Ok(())
}

fn target_widget(request: &SemanticActionRequest) -> Result<NodeId, ProjectCommandError> {
    reference_widget(&request.target)
}

pub(crate) fn reference_widget(reference: &SemanticRef) -> Result<NodeId, ProjectCommandError> {
    let SemanticIdentity::DocumentPath { path, .. } = &reference.identity else {
        return Err(invalid("UI target must use a document path"));
    };
    path.as_str()
        .strip_prefix("ui/widget/")
        .ok_or_else(|| invalid("target is not a UI widget"))?
        .parse::<NodeId>()
        .map_err(|_| invalid("invalid UI widget ID"))
}

/// Complete canonical reference to an author Widget in its owning resource.
pub fn widget_ref(asset: AssetId, id: NodeId) -> SemanticRef {
    SemanticRef::document_path(
        name("ui.widget"),
        asset.into_raw(),
        SemanticPath::new(format!("ui/widget/{}", id)).expect("UI widget path is valid"),
    )
}

fn argument<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a SemanticValue, ProjectCommandError> {
    request
        .arguments
        .get(&name(key))
        .ok_or_else(|| invalid(format!("missing argument {key}")))
}

fn argument_text<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a str, ProjectCommandError> {
    text(argument(request, key)?)
}

fn argument_integer(
    request: &SemanticActionRequest,
    key: &str,
) -> Result<i64, ProjectCommandError> {
    match argument(request, key)? {
        SemanticValue::Integer(value) => Ok(*value),
        _ => Err(invalid(format!("argument {key} must be an integer"))),
    }
}

fn argument_reference<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a SemanticRef, ProjectCommandError> {
    match argument(request, key)? {
        SemanticValue::Reference(reference) => Ok(reference),
        _ => Err(invalid(format!("argument {key} must be a reference"))),
    }
}

fn text(value: &SemanticValue) -> Result<&str, ProjectCommandError> {
    match value {
        SemanticValue::Text(value) => Ok(value),
        _ => Err(invalid("value must be text")),
    }
}

fn boolean(value: &SemanticValue) -> Result<bool, ProjectCommandError> {
    match value {
        SemanticValue::Bool(value) => Ok(*value),
        _ => Err(invalid("value must be boolean")),
    }
}

fn property(name_value: &str, value: SemanticValue) -> (SemanticName, SemanticProperty) {
    (
        name(name_value),
        SemanticProperty {
            value,
            mutable: true,
            sensitive: false,
        },
    )
}

fn name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("built-in UI semantic name is valid")
}

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

fn adapter_failure(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::AdapterFailure, message)
}

fn adapter_error(error: impl std::fmt::Display) -> ProjectCommandError {
    adapter_failure(error.to_string())
}

#[cfg(test)]
mod constructor_query_budget_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[cfg(target_arch = "wasm32")]
    use wasm_bindgen_test::wasm_bindgen_test;
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
    fn complete_contract_budget_errors_and_display_summary_policy_are_distinct() {
        let mut ids = SequenceIdGenerator::new(9_810_000);
        let asset = ids.generate();
        let adapter = UiProjectAdapter::new();
        let bytes = adapter.create_layout_document(asset).unwrap();
        for key in ["ui.resource_contract", "ui.constructor_exports"] {
            let mut snapshot = adapter.current_snapshot_base(asset, &bytes, 0).unwrap();
            snapshot.nodes[0].properties.insert(
                name(key),
                property(
                    key,
                    SemanticValue::Text("x".repeat(cell_project::DOMAIN_QUERY_MAX_BYTES)),
                )
                .1,
            );
            assert_eq!(
                bound_ui_query_projections(&mut snapshot).unwrap_err().code,
                ProjectErrorCode::BudgetExceeded
            );
        }
        let mut snapshot = adapter.current_snapshot_base(asset, &bytes, 0).unwrap();
        let complete = SemanticValue::Text("x".repeat(64 * 1024));
        for key in [
            "ui.resource_contract",
            "ui.constructor_exports",
            "ui.resource_instance",
            "ui.attachment",
            "behavior.attachment_record",
        ] {
            snapshot.nodes[0]
                .properties
                .insert(name(key), property(key, complete.clone()).1);
        }
        bound_ui_query_projections(&mut snapshot).unwrap();
        for key in ["ui.resource_contract", "ui.constructor_exports"] {
            assert_eq!(snapshot.nodes[0].properties[&name(key)].value, complete);
        }
        for key in [
            "ui.resource_instance",
            "ui.attachment",
            "behavior.attachment_record",
        ] {
            let SemanticValue::Object(summary) = &snapshot.nodes[0].properties[&name(key)].value
            else {
                panic!()
            };
            assert_eq!(summary[&name("ui.omitted")], SemanticValue::Bool(true));
        }
    }
}
