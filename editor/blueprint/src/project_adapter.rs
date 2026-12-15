use crate::{
    BlueprintEditor, BlueprintNodeRegistry, BlueprintSemanticAdapter, INPUT_EVENT_CREATE_ACTION,
    KEY_EVENT_SET_MODIFIERS_ACTION, NodeId, NodeProperty, NodeTemplate,
};
use cell_project::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult, ProjectErrorCode,
};
use cell_semantics::{
    SemanticActionRequest, SemanticDiff, SemanticName, SemanticRef, SemanticSnapshot, SemanticValue,
};
use db::{AssetId, AssetKind};
use math::Vec2;

const BLUEPRINT_SEMANTIC_DOMAIN: &str = "cell.blueprint";

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "project_adapter_domain_identity_tests.rs"]
mod borrowed_domain_identity_tests;

#[derive(Default)]
pub struct BlueprintProjectAdapter {
    environment:
        crate::program_adapter::incremental::node_budget::domain_environment::EnvironmentSlot,
}
impl BlueprintProjectAdapter {
    pub fn new() -> Self {
        Self::default()
    }
    /// Complete current author projection for an already prepared source lease.
    /// This has no query pruning, paging or source enrichment. The owning read
    /// operation reserves its projection cost before calling this pure reader.
    pub fn author_snapshot(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let environment = self.environment.require()?;
        let host = crate::standalone_host::PreparedProgramHost {
            catalog: environment.catalog(),
            registry: environment.registry(),
        };
        let document = crate::program_document::decode_program_with_host(bytes, &host)?;
        crate::program_adapter::snapshot_with_host(asset, revision, &document, None, &host)
    }
    pub fn decode_program(
        &self,
        bytes: &[u8],
    ) -> Result<crate::BlueprintProgramDocument, ProjectCommandError> {
        crate::decode_program(bytes)
    }
    pub fn decode_graph(
        &self,
        bytes: &[u8],
        requested: Option<crate::GraphTarget>,
    ) -> Result<(crate::GraphTarget, BlueprintEditor), ProjectCommandError> {
        let doc = crate::decode_program(bytes)?;
        let d = doc.attachment.inline_definition().ok_or_else(|| {
            invalid_request("Shared graph must be opened at its actual Library source")
        })?;
        let target = requested.unwrap_or(crate::GraphTarget::Definition {
            definition: d.id,
            graph: doc.main_graph,
        });
        let crate::GraphTarget::Definition { definition, graph } = target;
        if definition != d.id {
            return Err(invalid_request("foreign definition"));
        }
        let editor = BlueprintEditor::from_graph_data(
            d.graph(graph)
                .ok_or_else(|| invalid_request("graph missing"))?,
        )
        .map_err(adapter_error)?;
        Ok((target, editor))
    }
    /// Local projection of a confirmed field command. Library metadata is
    /// borrowed from the same frozen author snapshot as `baseline`; only the
    /// touched node family and exact property payload participate in comparison.
    pub fn replay_confirmed_property_for_graph_with_libraries(
        &self,
        asset: AssetId,
        graph: crate::GraphTarget,
        revision: u64,
        baseline: &BlueprintEditor,
        libraries: &[blueprint_definition::LibraryImport],
        request: &SemanticActionRequest,
        confirmed: &SemanticDiff,
    ) -> Option<BlueprintEditor> {
        let property = argument_text(request, "blueprint.property_name").ok()?;
        if !matches!(
            property,
            "blueprint.library_input" | "blueprint.library_parameter"
        ) {
            return self.replay_confirmed_property_for_graph(
                asset, graph, revision, baseline, request, confirmed,
            );
        }
        if request.operation.as_str() != "blueprint.property_set"
            || request.expected_revision != Some(revision)
            || request.dry_run
        {
            return None;
        }
        cell_project::validate_domain_request(
            crate::behavior::behavior_operation_schema_ref(),
            request,
        )
        .ok()?;
        let node = target_node(request).ok()?;
        if request.target != crate::node_semantic_ref(asset.into_raw(), graph, node) {
            return None;
        }
        let registry = BlueprintNodeRegistry::new();
        let mut before = BlueprintSemanticAdapter::new_for_graph(
            asset.into_raw(),
            graph,
            revision,
            baseline,
            &registry,
        )
        .node_family_snapshot(node)?;
        let old = &baseline.node(node)?.property;
        let mut projected = baseline.clone();
        crate::function_library::apply_override_from_imports(
            libraries,
            &mut projected.node_mut(node)?.property,
            property,
            argument(request, "blueprint.property_value").ok()?,
        )
        .ok()?;
        projected.selected_node = None;
        let mut after = BlueprintSemanticAdapter::new_for_graph(
            asset.into_raw(),
            graph,
            revision.checked_add(1)?,
            &projected,
            &registry,
        )
        .node_family_snapshot(node)?;
        for node in before.nodes.iter_mut().chain(&mut after.nodes) {
            crate::behavior::normalize_graph_node(node);
        }
        let mut expected = cell_semantics::diff_complete_snapshots(&before, &after).ok()?;
        let new = &projected.node(node)?.property;
        if old != new {
            expected.changes.insert(
                0,
                cell_semantics::SemanticChange::PropertyChanged {
                    target: request.target.clone(),
                    property: semantic_name("behavior.node_property"),
                    // NodeDelta receipts encode field records through Value,
                    // whose object order differs from direct struct encoding.
                    // Reproduce those exact bytes before comparing the receipt.
                    before: Some(SemanticValue::Text(
                        serde_json::to_string(&serde_json::to_value(old).ok()?).ok()?,
                    )),
                    after: Some(SemanticValue::Text(
                        serde_json::to_string(&serde_json::to_value(new).ok()?).ok()?,
                    )),
                },
            );
        }
        (expected.changes.len() == confirmed.changes.len()
            && expected.changes.iter().all(|change| {
                confirmed
                    .changes
                    .iter()
                    .filter(|candidate| *candidate == change)
                    .count()
                    == 1
            }))
        .then_some(projected)
    }

    pub fn replay_confirmed_property_for_graph(
        &self,
        asset: AssetId,
        graph: crate::GraphTarget,
        revision: u64,
        baseline: &BlueprintEditor,
        request: &SemanticActionRequest,
        confirmed: &SemanticDiff,
    ) -> Option<BlueprintEditor> {
        if request.operation.as_str() != "blueprint.property_set"
            || request.expected_revision != Some(revision)
            || argument_text(request, "blueprint.property_name").ok()? == "blueprint.arguments"
        {
            return None;
        }
        let node = target_node(request).ok()?;
        if request.target != crate::node_semantic_ref(asset.into_raw(), graph, node) {
            return None;
        }
        let registry = BlueprintNodeRegistry::new();
        let mut before = BlueprintSemanticAdapter::new_for_graph(
            asset.into_raw(),
            graph,
            revision,
            baseline,
            &registry,
        )
        .node_family_snapshot(node)?;
        let mut projected = baseline.clone();
        apply_semantic_request_for_graph(
            &mut projected,
            &registry,
            asset.into_raw(),
            graph,
            request,
        )
        .ok()?;
        projected.selected_node = None;
        let mut after = BlueprintSemanticAdapter::new_for_graph(
            asset.into_raw(),
            graph,
            revision.checked_add(1)?,
            &projected,
            &registry,
        )
        .node_family_snapshot(node)?;
        {
            for node in before.nodes.iter_mut().chain(&mut after.nodes) {
                crate::behavior::normalize_graph_node(node);
            }
        }
        let mut expected = cell_semantics::diff_complete_snapshots(&before, &after).ok()?;
        {
            let record = crate::behavior::expected_graph_record_diff(
                asset.into_raw(),
                graph,
                &baseline.to_graph_data().ok()?,
                &projected.to_graph_data().ok()?,
            )
            .ok()?;
            expected.changes.splice(0..0, record.changes);
        }
        for change in &confirmed.changes {
            if let cell_semantics::SemanticChange::PropertyChanged {
                target,
                property,
                before: Some(SemanticValue::Text(old)),
                after: Some(SemanticValue::Text(new)),
            } = change
            {
                if property.as_str() != "behavior.attachment_record" {
                    continue;
                }
                if old.len() > 32 * 1024 * 1024 || new.len() > 32 * 1024 * 1024 {
                    return None;
                }
                let mut attachment: crate::BehaviorAttachment<
                    cell_project::ProjectDomainAssetReference,
                    crate::NoLocalTarget,
                > = serde_json::from_str(old).ok()?;
                if *target
                    != crate::attachment_authoring::attachment_ref(
                        asset.into_raw(),
                        attachment.slot_id,
                    )
                {
                    return None;
                }
                let crate::GraphTarget::Definition {
                    definition,
                    graph: graph_id,
                } = graph;
                let body = attachment.inline_definition_mut()?;
                if body.id != definition {
                    return None;
                }
                let data = &mut body.graphs.iter_mut().find(|g| g.id == graph_id)?.data;
                if *data != baseline.to_graph_data().ok()? {
                    return None;
                }
                *data = projected.to_graph_data().ok()?;
                if serde_json::to_string(&attachment).ok()? != *new {
                    return None;
                }
                expected.changes.push(change.clone());
            }
        }
        (expected.changes.len() == confirmed.changes.len()
            && expected.changes.iter().all(|change| {
                confirmed
                    .changes
                    .iter()
                    .filter(|candidate| *candidate == change)
                    .count()
                    == 1
            }))
        .then_some(projected)
    }
}
impl ProjectDomainAdapter for BlueprintProjectAdapter {
    fn supports_document_project_creation(&self) -> bool {
        true
    }

    fn document_operation_schema(
        &self,
    ) -> Result<cell_project::ProjectDomainSchema, ProjectCommandError> {
        Ok(crate::document_pages::schema(self.operation_schema()?))
    }

    fn encode_document_pages(
        &self,
        asset: AssetId,
        kind: &AssetKind,
        bytes: &[u8],
    ) -> Result<cell_project::ProjectDocumentPages, ProjectCommandError> {
        crate::document_pages::encode(self.environment.require()?.as_ref(), asset, kind, bytes)
    }

    fn open_document_pages(
        &self,
        asset: AssetId,
        kind: &AssetKind,
        pages: &cell_project::ProjectDocumentPages,
    ) -> Result<std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>, ProjectCommandError>
    {
        crate::document_pages::open(self.environment.require()?, asset, kind, pages)
    }

    fn prepare_document_resource_page_changes(
        &self,
        revision: u64,
        source: &std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>,
        pages: &cell_project::ProjectDocumentPages,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDocumentPageChanges, ProjectCommandError> {
        crate::document_pages::prepare_library_call(
            self.environment.require()?,
            revision,
            source,
            pages,
            request,
            context,
            sources,
        )
    }

    fn prepare_document_page_changes(
        &self,
        asset: AssetId,
        revision: u64,
        source: &std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>,
        pages: &cell_project::ProjectDocumentPages,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
    ) -> Result<cell_project::ProjectDocumentPageChanges, ProjectCommandError> {
        crate::document_pages::prepare(asset, revision, source, pages, request, context)
    }

    fn supports_independent_working_read(
        &self,
        asset: AssetId,
        root: &dyn cell_project::ProjectDomainWorkingState,
    ) -> bool {
        crate::document_pages::can_query(asset, root)
    }

    fn query_working_page(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        revision: u64,
        root: &dyn cell_project::ProjectDomainWorkingState,
        query: &cell_semantics::SemanticQuery,
        offset: usize,
        limit: usize,
        projection: Option<&cell_project::ProjectDomainProjection>,
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<Option<(SemanticSnapshot, usize)>, ProjectCommandError> {
        crate::document_pages::query(
            self.environment.require()?.as_ref(),
            project,
            asset,
            revision,
            root,
            query,
            offset,
            limit,
            projection,
            budget,
        )
    }

    fn prepare_environment(
        &self,
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<(), ProjectCommandError> {
        self.environment.prepare(budget, |budget| {
            crate::schema_environment::prepare(budget)?;
            crate::schema_environment::require(
                crate::action_schema_source::ActionSchemaFlavor::CurrentProject,
            )
        })
    }
    fn supports_allocation_free_empty_import_blob_validation(&self) -> bool {
        // This adapter inherits the trait's allocation-free Ok(None) begin hook.
        // EnvironmentSlot preparation is separate and keeps its original charges.
        true
    }
    fn supports_retained_cause_validation(&self) -> bool {
        true
    }
    fn supports_same_job_delta_transition_reuse(&self) -> bool {
        // validate_persisted_delta only consumes the complete owner/schema and
        // payload. Working transitions use their immutable source root and its
        // frozen registry/environment; EnvironmentSlot is initialized once.
        // No mutable host policy participates in these two pure operations.
        true
    }
    fn supports_same_job_frozen_save_reuse(&self) -> bool {
        // Full decode/validate/canonicalize/open all use the same OnceLock
        // PreparedEnvironment; document identities are required wire fields.
        // Working retains that immutable environment for its Delta reducers.
        // Blueprint has no import-blob validator, and Core excludes references,
        // pins and auxiliary data and rechecks current limits/authorizations.
        true
    }
    fn supports_ready_cold_material_reuse(&self) -> bool {
        true
    }
    fn cold_ready_rules_epoch(&self) -> Option<std::sync::Arc<dyn std::any::Any + Send + Sync>> {
        self.environment
            .require()
            .ok()
            .map(|epoch| epoch as std::sync::Arc<dyn std::any::Any + Send + Sync>)
    }
    fn supports_same_job_checkpoint_save_reuse(&self) -> bool {
        // The same closed prepared environment also covers exact inputs
        // shared by a checkpoint and its historical Save proof state.
        true
    }
    fn supports_same_job_saved_image_reuse(&self) -> bool {
        // The same immutable PreparedEnvironment closes Full and Delta image
        // validation. Core independently binds this narrower Saved-only borrow
        // to the exact publication/catalog/index and freshly verifies its CAS.
        true
    }
    fn validate_persistent_action(
        &self,
        asset: AssetId,
        source: &dyn cell_project::ProjectDomainWorkingState,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<(), ProjectCommandError> {
        crate::program_adapter::incremental::node_budget::validate_program_action_source(
            asset, source, revision, request,
        )
    }
    fn conservative_working_state_open_budget(&self) -> bool {
        true
    }
    fn canonical_document_size_upper_bound(
        &self,
        bytes: &[u8],
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<Option<usize>, ProjectCommandError> {
        let environment = self.environment.require()?;
        crate::program_adapter::incremental::node_budget::canonical_upper(
            bytes,
            budget,
            &environment,
        )
        .map(Some)
    }
    fn working_state_open_upper_bound(
        &self,
        _asset: AssetId,
        bytes: &[u8],
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<Option<cell_project::ProjectDomainWorkingStateOpenUpperBound>, ProjectCommandError>
    {
        let environment = self.environment.require()?;
        crate::program_adapter::incremental::node_budget::opening_upper(
            bytes,
            budget,
            environment.as_ref(),
        )
        .map(Some)
    }
    fn requires_local_identity_allocation(&self, request: &SemanticActionRequest) -> bool {
        request.operation.as_str() == "behavior.function_extract"
    }

    fn apply_action_with_context(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        sources: &cell_project::ProjectDomainDescriptors,
        context: &cell_project::ProjectDomainActionContext<'_>,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let apply = || self.apply_action_with_sources(asset, bytes, revision, request, sources);
        if self.requires_local_identity_allocation(request) {
            crate::behavior::author_identity::with_full_allocation(context, asset, apply)
        } else {
            apply()
        }
    }

    fn supports_full_action(&self, request: &SemanticActionRequest) -> bool {
        matches!(
            request.operation.as_str(),
            "blueprint.organize" | "behavior.function_extract"
        )
    }

    fn full_action_upper_bound(
        &self,
        _asset: AssetId,
        source: &dyn cell_project::ProjectDomainWorkingState,
        _revision: u64,
        request: &SemanticActionRequest,
        request_bytes: u64,
    ) -> Result<Option<cell_project::ProjectDomainFullActionUpperBound>, ProjectCommandError> {
        if !self.supports_full_action(request) {
            return Ok(None);
        }
        crate::program_adapter::incremental::node_budget::complete_graph_upper(
            source,
            request,
            request_bytes,
        )
        .map(Some)
    }

    fn supports_resource_action(&self, request: &SemanticActionRequest) -> bool {
        request.operation.as_str() == "blueprint.library_call_create"
    }
    fn resource_action_upper_bound(
        &self,
        source: &dyn cell_project::ProjectDomainWorkingState,
        request: &SemanticActionRequest,
        request_bytes: u64,
    ) -> Result<Option<cell_project::ProjectDomainFullActionUpperBound>, ProjectCommandError> {
        crate::program_adapter::incremental::node_budget::resource_create_upper(
            source,
            request,
            request_bytes,
        )
    }
    fn resource_action_sources(
        &self,
        _source: &dyn cell_project::ProjectDomainWorkingState,
        request: &SemanticActionRequest,
    ) -> Result<Vec<cell_project::ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(crate::function_library::request_package_source(request)?
            .map(crate::function_library::package_source_reference)
            .into_iter()
            .collect())
    }
    fn prepare_resource_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        sources: &cell_project::ProjectDomainDescriptors,
        _context: &cell_project::ProjectDomainActionContext<'_>,
        prepare: &cell_project::ProjectDomainPrepareContext,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let environment = self.environment.require()?;
        crate::program_adapter::create_library_call(
            asset,
            bytes,
            revision,
            request,
            sources,
            prepare,
            &crate::standalone_host::PreparedProgramHost {
                catalog: environment.catalog(),
                registry: environment.registry(),
            },
        )
    }
    fn typed_action_upper_bound(
        &self,
        asset: AssetId,
        source: &dyn cell_project::ProjectDomainWorkingState,
        _revision: u64,
        request: &SemanticActionRequest,
        request_bytes: u64,
    ) -> Result<Option<cell_project::ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
        crate::program_adapter::incremental::node_budget::prepare_for_source(
            asset,
            source,
            request,
            request_bytes,
        )
    }
    fn validate_persisted_delta(
        &self,
        asset: AssetId,
        schema: &str,
        delta: &serde_json::Value,
    ) -> Result<(), ProjectCommandError> {
        if delta.get("property_noop").is_some() || delta.get("wire_noop").is_some() {
            return Err(invalid_request(
                "property no-op proof cannot enter persistent history",
            ));
        }
        if schema != crate::program_adapter::incremental::PROGRAM_SCHEMA {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "persistent working schema differs",
            ));
        }
        if delta.get("property_topology").is_some() {
            return Err(invalid_request(
                "PropertyTopology is not a current Program delta",
            ));
        }
        if delta.get("definition_declarations").is_some() {
            crate::program_adapter::incremental::validate_program_declaration_delta(asset, delta)?;
        } else if delta.get("node_delete").is_some() {
            crate::program_adapter::incremental::node_delete::validate_persisted(asset, delta)?;
        } else if delta.get("pin_shape").is_some() {
            crate::program_adapter::incremental::pin_shape::validate_persisted(asset, delta)?;
        } else if delta.get("wire_patch").is_some() {
            crate::program_adapter::incremental::wire_patch::validate_persisted(asset, delta)?;
        } else if delta.get("node_insert").is_some() {
            crate::program_adapter::incremental::node_insert::validate_persisted(asset, delta)?;
        } else {
            if matches!(
                delta.get("topology").and_then(serde_json::Value::as_str),
                Some("pin_connect" | "pin_disconnect" | "nodes_delete")
            ) {
                return Err(invalid_request(
                    "standalone topology wire variant is not current",
                ));
            }
            if delta
                .get("edit")
                .and_then(|e| e.get("field"))
                .and_then(serde_json::Value::as_str)
                == Some("LibraryErrorMode")
            {
                return Err(invalid_request("Program mode changes require PinShape1"));
            }
            crate::validate_persisted_blueprint_delta(asset, delta)?;
        }
        Ok(())
    }

    fn persistence_descriptor(&self) -> Option<cell_project::ProjectDomainPersistenceDescriptor> {
        Some(cell_project::ProjectDomainPersistenceDescriptor {
            canonical_codec: crate::program_document::BLUEPRINT_PROGRAM_SCHEMA_ID,
            canonical_version: crate::program_document::BLUEPRINT_PROGRAM_SCHEMA_VERSION,
            working_schema: crate::program_adapter::incremental::PROGRAM_SCHEMA,
            delta_version: 1,
            operations: &[
                "blueprint.organize",
                "behavior.function_extract",
                "blueprint.node_create",
                INPUT_EVENT_CREATE_ACTION,
                "blueprint.key_event_create",
                "blueprint.key_event_set_input",
                KEY_EVENT_SET_MODIFIERS_ACTION,
                "blueprint.library_call_create",
                "blueprint.node_move",
                "blueprint.nodes_move",
                "blueprint.node_delete",
                "blueprint.nodes_delete",
                "blueprint.pin_connect",
                "blueprint.pin_disconnect",
                "blueprint.property_set",
                "blueprint.library_error_mode",
            ],
            max_body_bytes: 32 * 1024 * 1024,
            max_delta_bytes: 4 * 1024 * 1024,
            max_paired_diff_bytes: 8 * 1024 * 1024,
        })
    }
    /// Explicit cold canonicalization, never the original-byte fast path.
    /// Program bytes contain no owning Asset field. Core must bind these exact
    /// bytes to its typed image/body reference and source; full delta refs bind
    /// the owner during editing. A Namespaced ID is not ownership evidence.
    fn canonical_image_bytes(
        &self,
        _asset: AssetId,
        bytes: &[u8],
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let environment = self.environment.require()?;
        let host = crate::standalone_host::PreparedProgramHost {
            catalog: environment.catalog(),
            registry: environment.registry(),
        };
        crate::program_document::encode_program_with_host(
            &crate::program_document::decode_program_with_host(bytes, &host)?,
            &host,
        )
    }
    fn supports_noop_action(&self, request: &SemanticActionRequest) -> bool {
        matches!(
            request.operation.as_str(),
            "blueprint.nodes_move"
                | "blueprint.key_event_set_input"
                | KEY_EVENT_SET_MODIFIERS_ACTION
                | "blueprint.pin_connect"
                | "blueprint.pin_disconnect"
                | "blueprint.property_set"
        ) || request.operation.as_str() == "blueprint.library_error_mode"
            || crate::function_library::is_context_request(request)
            || crate::function_library::is_override_request(request)
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(crate::program_adapter::incremental::PROGRAM_SCHEMA)
    }
    fn open_working_state(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<
        Option<std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>>,
        ProjectCommandError,
    > {
        let environment = self.environment.require()?;
        environment.require_record_construction_plan()?;
        crate::program_adapter::incremental::open_program_with_environment(
            asset,
            bytes,
            environment,
        )
    }
    fn open_working_state_shared(
        &self,
        asset: AssetId,
        bytes: std::sync::Arc<Vec<u8>>,
    ) -> Result<
        Option<std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>>,
        ProjectCommandError,
    > {
        let environment = self.environment.require()?;
        environment.require_record_construction_plan()?;
        crate::program_adapter::incremental::open_program_shared_with_environment(
            asset,
            bytes,
            environment,
        )
    }
    fn domain(&self) -> SemanticName {
        semantic_name(BLUEPRINT_SEMANTIC_DOMAIN)
    }
    fn borrowed_domain(&self) -> Option<&str> {
        Some(BLUEPRINT_SEMANTIC_DOMAIN)
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        matches!(kind, AssetKind::Blueprint)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        let environment = self.environment.require()?;
        crate::program_adapter::empty_with_host(
            asset,
            &crate::standalone_host::PreparedProgramHost {
                catalog: environment.catalog(),
                registry: environment.registry(),
            },
        )
    }
    fn initial_document_size_upper_bound(&self) -> Option<usize> {
        // 固定初始图的身份完全由 AssetId 命名空间派生；正文和规范编码共用此上界。
        Some(64 * 1024)
    }
    fn duplicate_document_size_upper_bound(&self, input_len: usize) -> Option<usize> {
        // Reference 已核规范 JSON 重映射只替换固定宽度身份，另留有限编码余量。
        input_len.checked_mul(2)?.checked_add(4096)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        let environment = self.environment.require()?;
        crate::program_document::decode_program_with_host(
            bytes,
            &crate::standalone_host::PreparedProgramHost {
                catalog: environment.catalog(),
                registry: environment.registry(),
            },
        )
        .map(|_| ())
    }
    fn validate_commit(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.validate_document(bytes)
    }
    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        _: AssetId,
        bytes: &[u8],
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        let environment = self.environment.require()?;
        crate::program_adapter::relations_with_host(
            bytes,
            sources,
            &crate::standalone_host::PreparedProgramHost {
                catalog: environment.catalog(),
                registry: environment.registry(),
            },
        )
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<cell_project::ProjectDomainAssetReference>, ProjectCommandError> {
        let environment = self.environment.require()?;
        crate::program_adapter::references_with_host(
            bytes,
            &crate::standalone_host::PreparedProgramHost {
                catalog: environment.catalog(),
                registry: environment.registry(),
            },
        )
    }
    fn operation_schema(&self) -> Result<cell_project::ProjectDomainSchema, ProjectCommandError> {
        Ok(self.environment.require()?.operation_schema().clone())
    }
    fn query_source_requirements(
        &self,
        _: AssetId,
        bytes: &[u8],
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        let environment = self.environment.require()?;
        crate::program_adapter::source_requirements_with_host(
            bytes,
            sources,
            &crate::standalone_host::PreparedProgramHost {
                catalog: environment.catalog(),
                registry: environment.registry(),
            },
        )
    }
    fn action_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        request: &SemanticActionRequest,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        let current = self.query_source_requirements(asset, bytes, sources)?;
        let environment = self.environment.require()?;
        let requested = crate::attachment_authoring::requested_attachment_source_requirements(
            request,
            sources,
            &crate::standalone_host::PreparedProgramHost {
                catalog: environment.catalog(),
                registry: environment.registry(),
            },
            Clone::clone,
        )?;
        Ok(crate::public_interface::merge_relation_checks([
            current, requested,
        ]))
    }

    fn query_snapshot_with_project(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let environment = self.environment.require()?;
        crate::program_adapter::query_with_host(
            project,
            asset,
            bytes,
            revision,
            &Default::default(),
            &crate::standalone_host::PreparedProgramHost {
                catalog: environment.catalog(),
                registry: environment.registry(),
            },
        )
    }
    fn query_snapshot_with_sources(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let environment = self.environment.require()?;
        crate::program_adapter::query_with_host(
            project,
            asset,
            bytes,
            revision,
            sources,
            &crate::standalone_host::PreparedProgramHost {
                catalog: environment.catalog(),
                registry: environment.registry(),
            },
        )
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let environment = self.environment.require()?;
        crate::program_adapter::apply_with_host(
            asset,
            bytes,
            revision,
            request,
            &Default::default(),
            crate::property_pin_birth::PinIdentitySource::ProgramConfirmed(None),
            &crate::standalone_host::PreparedProgramHost {
                catalog: environment.catalog(),
                registry: environment.registry(),
            },
        )
    }
    fn apply_action_with_sources(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let environment = self.environment.require()?;
        crate::program_adapter::apply_with_host(
            asset,
            bytes,
            revision,
            request,
            sources,
            crate::property_pin_birth::PinIdentitySource::ProgramConfirmed(None),
            &crate::standalone_host::PreparedProgramHost {
                catalog: environment.catalog(),
                registry: environment.registry(),
            },
        )
    }

    fn duplicate_document_with_identities(
        &self,
        _source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let environment = self.environment.require()?;
        crate::program_adapter::duplicate_with_host(
            destination,
            bytes,
            identities,
            &crate::standalone_host::PreparedProgramHost {
                catalog: environment.catalog(),
                registry: environment.registry(),
            },
        )
    }
    fn duplicate_document_with_sources(
        &self,
        _source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let environment = self.environment.require()?;
        crate::program_adapter::duplicate_with_sources_and_host(
            destination,
            bytes,
            identities,
            sources,
            &crate::standalone_host::PreparedProgramHost {
                catalog: environment.catalog(),
                registry: environment.registry(),
            },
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
            return Err(invalid_request("Blueprint has no auxiliary package blocks"));
        }
        self.duplicate_document_with_identities(source, context.identity.asset, bytes, identities)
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
            return Err(invalid_request("Blueprint has no auxiliary package blocks"));
        }
        self.duplicate_document_with_sources(
            source,
            context.identity.asset,
            bytes,
            identities,
            sources,
        )
    }
}
pub(crate) fn validate_identities(editor: &BlueprintEditor) -> Result<(), ProjectCommandError> {
    let mut nodes = std::collections::BTreeSet::new();
    let mut pins = std::collections::BTreeSet::new();
    for node in &editor.nodes {
        if !nodes.insert(node.id)
            || node.pin_ids.len() != node.pin_count()
            || node.pin_ids.iter().any(|id| !pins.insert(*id))
        {
            return Err(adapter_failure(
                "duplicate node/pin identity or invalid pin inventory",
            ));
        }
        if node.template == NodeTemplate::FormatText
            && !(1..=8).contains(&node.format_text_arguments)
        {
            return Err(adapter_failure("invalid Format Text argument count"));
        }
    }
    for connection in &editor.connections {
        if editor
            .node(connection.from_node)
            .and_then(|node| node.pin_id(connection.from_pin))
            .is_none()
            || editor
                .node(connection.to_node)
                .and_then(|node| node.pin_id(connection.to_pin))
                .is_none()
        {
            return Err(adapter_failure("connection points to missing node or pin"));
        }
    }
    editor
        .to_graph_data()
        .map_err(|error| adapter_failure(format!("invalid graph: {error:?}")))?;
    Ok(())
}

/// Shared pure author reducer for one explicitly scoped graph. Publication belongs to its owner Adapter.
pub fn apply_semantic_request_for_graph(
    editor: &mut BlueprintEditor,
    registry: &BlueprintNodeRegistry,
    document: cell_id::CellId,
    graph: crate::GraphTarget,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    validate_scoped_request(editor, document, graph, request)?;
    let mut candidate = editor.clone();
    apply_scoped_reducer(
        &mut candidate,
        registry,
        request,
        None,
        crate::property_pin_birth::PinIdentitySource::Unconfirmed,
    )?;
    *editor = candidate;
    Ok(())
}

/// Explicit pure reference reducer for a caller-supplied Project preparation
/// context. The data context grants no publication rights; Core supplies its
/// original CID/cursor on the actual persistent producer path.
pub(crate) fn apply_semantic_request_for_graph_with_context(
    editor: &mut BlueprintEditor,
    registry: &BlueprintNodeRegistry,
    document: cell_id::CellId,
    graph: crate::GraphTarget,
    request: &SemanticActionRequest,
    context: &cell_project::ProjectDomainPrepareContext,
) -> Result<(), ProjectCommandError> {
    if context.asset().into_raw() != document {
        return Err(invalid_request("create context asset differs"));
    }
    validate_scoped_request(editor, document, graph, request)?;
    let birth =
        crate::program_adapter::incremental::node_insert::NodeCreateBirth::from_context(context);
    let mut candidate = editor.clone();
    let property_birth = crate::property_pin_birth::PropertyPinBirth::from_context(
        db::AssetId::from_raw(document),
        context,
    )?;
    apply_scoped_reducer(
        &mut candidate,
        registry,
        request,
        Some(&birth),
        crate::property_pin_birth::PinIdentitySource::ProgramConfirmed(Some(&property_birth)),
    )?;
    *editor = candidate;
    Ok(())
}

/// One action on a disposable batch projection. Target/argument/identity rules
/// are exactly the confirmed single-action kernel; this entry alone does not
/// publish, emit a Diff, or clone the complete graph for rollback. The enclosing
/// transaction owns rollback and must validate/commit the final GraphData.
pub(crate) fn apply_semantic_request_for_graph_in_candidate_with_context(
    editor: &mut BlueprintEditor,
    registry: &BlueprintNodeRegistry,
    document: cell_id::CellId,
    graph: crate::GraphTarget,
    request: &SemanticActionRequest,
    context: &cell_project::ProjectDomainPrepareContext,
) -> Result<(), ProjectCommandError> {
    if context.asset().into_raw() != document {
        return Err(invalid_request("create context asset differs"));
    }
    validate_scoped_request(editor, document, graph, request)?;
    let birth =
        crate::program_adapter::incremental::node_insert::NodeCreateBirth::from_context(context);
    let property_birth = crate::property_pin_birth::PropertyPinBirth::from_context(
        db::AssetId::from_raw(document),
        context,
    )?;
    apply_scoped_reducer(
        editor,
        registry,
        request,
        Some(&birth),
        crate::property_pin_birth::PinIdentitySource::ProgramConfirmed(Some(&property_birth)),
    )?;
    // Retain the original per-record and inventory limits without constructing
    // another author graph. All current source records were validated on entry.
    let changed = crate::parse_node_target(&request.target)
        .map(|(_, _, id)| id)
        .or_else(|| {
            (request.operation.as_str() == "blueprint.node_create")
                .then(|| editor.nodes.last().map(|n| n.id))
                .flatten()
        });
    if let Some(id) = changed {
        let node = editor
            .node(id)
            .ok_or_else(|| invalid_request("changed candidate node missing"))?;
        crate::NodeData::from(node)
            .validate()
            .map_err(adapter_error)?;
        if editor
            .nodes
            .iter()
            .filter(|n| n.id != id)
            .any(|n| n.pin_ids.iter().any(|pin| node.pin_ids.contains(pin)))
        {
            return Err(invalid_request(
                "candidate Pin identity collides with current graph",
            ));
        }
    }
    let limits = crate::DefinitionLimits::default();
    if editor.nodes.len() > limits.nodes
        || editor.connections.len() > limits.connections
        || editor.nodes.iter().map(|n| n.pin_ids.len()).sum::<usize>() > limits.ports
    {
        return Err(invalid_request(
            "candidate graph inventory exceeds current limits",
        ));
    }
    Ok(())
}

/// The typed root already owns this disposable projection. Moving it here
/// avoids a redundant graph clone while preserving the same validation/reducer.
/// On failure the whole candidate is dropped; no caller-owned editor is changed.
pub(crate) fn apply_semantic_request_to_owned_candidate(
    mut editor: BlueprintEditor,
    registry: &BlueprintNodeRegistry,
    document: cell_id::CellId,
    graph: crate::GraphTarget,
    request: &SemanticActionRequest,
) -> Result<BlueprintEditor, ProjectCommandError> {
    validate_scoped_request(&editor, document, graph, request)?;
    apply_scoped_reducer(
        &mut editor,
        registry,
        request,
        None,
        crate::property_pin_birth::PinIdentitySource::Unconfirmed,
    )?;
    Ok(editor)
}

pub(crate) fn apply_semantic_request_for_graph_with_pin_identity(
    editor: &mut BlueprintEditor,
    registry: &BlueprintNodeRegistry,
    document: cell_id::CellId,
    graph: crate::GraphTarget,
    request: &SemanticActionRequest,
    identity: crate::property_pin_birth::PinIdentitySource<'_>,
) -> Result<(), ProjectCommandError> {
    validate_scoped_request(editor, document, graph, request)?;
    let mut candidate = editor.clone();
    apply_scoped_reducer(&mut candidate, registry, request, None, identity)?;
    *editor = candidate;
    Ok(())
}

fn validate_scoped_request(
    editor: &BlueprintEditor,
    document: cell_id::CellId,
    graph: crate::GraphTarget,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    fn check(
        reference: &SemanticRef,
        document: cell_id::CellId,
        graph: crate::GraphTarget,
    ) -> Result<(), ProjectCommandError> {
        let scope = crate::parse_graph_target(reference)
            .or_else(|| {
                crate::parse_node_target(reference).map(|(owner, target, _)| (owner, target))
            })
            .or_else(|| {
                crate::parse_pin_target(reference).map(|(owner, target, _, _)| (owner, target))
            });
        if scope != Some((document, graph)) {
            return Err(invalid_request(
                "Blueprint reference belongs to another graph or document",
            ));
        }
        Ok(())
    }
    fn arguments(
        value: &SemanticValue,
        document: cell_id::CellId,
        graph: crate::GraphTarget,
        depth: usize,
        count: &mut usize,
    ) -> Result<(), ProjectCommandError> {
        *count += 1;
        if depth > 64 || *count > 32768 {
            return Err(invalid_request("Blueprint argument scope budget exceeded"));
        }
        match value {
            SemanticValue::Reference(reference) => check(reference, document, graph)?,
            SemanticValue::List(values) => {
                for value in values {
                    arguments(value, document, graph, depth + 1, count)?;
                }
            }
            SemanticValue::Object(values) => {
                for value in values.values() {
                    arguments(value, document, graph, depth + 1, count)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    check(&request.target, document, graph)?;
    if request.dry_run {
        return Err(invalid_request("dry-run cannot enter the author reducer"));
    }
    let correct_target = match request.operation.as_str() {
        "blueprint.node_create"
        | "blueprint.organize"
        | "blueprint.nodes_move"
        | "blueprint.nodes_delete"
        | "blueprint.nodes_duplicate"
        | "blueprint.fragment_paste" => crate::parse_graph_target(&request.target).is_some(),
        "blueprint.node_move"
        | "blueprint.node_clone"
        | "blueprint.node_delete"
        | "blueprint.property_set" => crate::parse_node_target(&request.target).is_some(),
        "blueprint.pin_connect" | "blueprint.pin_disconnect" => {
            crate::parse_pin_target(&request.target).is_some()
        }
        _ => false,
    };
    if !correct_target {
        return Err(invalid_request(
            "Blueprint operation does not match its target kind",
        ));
    }
    if request.operation.as_str() == "blueprint.property_set"
        && node_dimension(argument_text(request, "blueprint.property_name")?).is_none()
        && target_node(request)
            .ok()
            .and_then(|id| editor.node(id))
            .is_some_and(|node| {
                matches!(
                    node.template,
                    NodeTemplate::FunctionEntry | NodeTemplate::Return
                )
            })
    {
        return Err(invalid_request(
            "函数入口和返回节点的属性由函数声明管理；可以移动节点，但不能禁用或独立改写签名",
        ));
    }
    let mut count = 0;
    for value in request.arguments.values() {
        arguments(value, document, graph, 0, &mut count)?;
    }
    Ok(())
}

/// One default-node constructor for both full and indexed author reducers.
/// Graph membership/identity freshness remain the owning reducer's responsibility.
pub(crate) fn planned_node_create(
    registry: &BlueprintNodeRegistry,
    request: &SemanticActionRequest,
    function_graph: bool,
    birth: &crate::program_adapter::incremental::node_insert::NodeCreateBirth,
) -> Result<(crate::NodeData, Option<crate::NodePresentation>), ProjectCommandError> {
    let kind =
        SemanticName::new(argument_text(request, "blueprint.node_kind")?).map_err(adapter_error)?;
    let template = registry
        .find_kind(&kind)
        .ok_or_else(|| invalid_request(format!("unknown Blueprint node kind {kind}")))?
        .template;
    if template == NodeTemplate::InputEvent {
        return Err(invalid_request(
            "Input Event requires the input event create operation",
        ));
    }
    if matches!(template, NodeTemplate::FunctionEntry | NodeTemplate::Return)
        || (function_graph
            && matches!(
                template,
                NodeTemplate::BeginPlay | NodeTemplate::EventParameter
            ))
    {
        return Err(invalid_request(
            "函数入口和返回节点由函数声明管理；请从入口引脚读取参数",
        ));
    }
    let position = match (
        request
            .arguments
            .get(&semantic_name("blueprint.position_x")),
        request
            .arguments
            .get(&semantic_name("blueprint.position_y")),
    ) {
        (None, None) => None,
        (Some(_), Some(_)) => {
            let p = [
                argument_number(request, "blueprint.position_x")? as f32,
                argument_number(request, "blueprint.position_y")? as f32,
            ];
            if p.iter().any(|v| !v.is_finite() || v.abs() > 10_000_000.) {
                return Err(invalid_request("invalid create position"));
            }
            Some(p)
        }
        _ => return Err(invalid_request("supply both layout coordinates or neither")),
    };
    let id = confirmed_create_id(request, birth)?;
    let node = crate::NodeData::new(id, template);
    let presentation = position.map(|position| crate::NodePresentation::for_node(&node, position));
    Ok((node, presentation))
}

/// Exact birth identity; the original default-node namespace remains stable.
pub(crate) fn confirmed_create_id(
    request: &SemanticActionRequest,
    birth: &crate::program_adapter::incremental::node_insert::NodeCreateBirth,
) -> Result<NodeId, ProjectCommandError> {
    let (owner, crate::GraphTarget::Definition { definition, graph }) =
        crate::parse_graph_target(&request.target)
            .ok_or_else(|| invalid_request("complete create graph target required"))?;
    let ids = cell_id::NamespacedIdGenerator::new(*birth.command_id.as_raw());
    let id = ids.derive(format!(
        "blueprint/node-create/v2/{owner}/{definition}/{graph}/{}/{:?}/{}/{}",
        request.request_id,
        request.expected_revision,
        birth.source_cursor.session,
        birth.source_cursor.seq
    ));
    if request.operation.as_str() == "blueprint.library_call_create" {
        let wire = serde_json::to_vec(request).map_err(adapter_error)?;
        return Ok(ids.derive(format!(
            "blueprint/library-create/v1/{owner}/{definition}/{graph}/{}/{}/{}/{}",
            db::BlobId::for_bytes(&wire),
            birth.source_cursor.session,
            birth.source_cursor.seq,
            request.request_id
        )));
    }
    Ok(id)
}

pub(crate) fn planned_create_for_definition(
    definition: &crate::BlueprintDefinition,
    registry: &BlueprintNodeRegistry,
    request: &SemanticActionRequest,
    function_graph: bool,
    birth: &crate::program_adapter::incremental::node_insert::NodeCreateBirth,
) -> Result<Option<(crate::NodeData, Option<crate::NodePresentation>)>, ProjectCommandError> {
    if request.operation.as_str() == "blueprint.library_call_create" {
        let (entry, position) = crate::function_library::creation_request(request)?;
        let plan = crate::function_library::CreationPlan::new(&definition.library_imports, &entry)?;
        if plan.metadata_changes() {
            return Ok(None);
        }
        let id = confirmed_create_id(request, birth)?;
        let import = cell_id::NamespacedIdGenerator::new(*id.as_raw()).derive("library-import");
        let (node, presentation) = plan.materialize(id, import, position)?;
        Ok(Some((node, Some(presentation))))
    } else {
        planned_node_create(registry, request, function_graph, birth).map(Some)
    }
}

fn apply_scoped_reducer(
    editor: &mut BlueprintEditor,
    registry: &BlueprintNodeRegistry,
    request: &SemanticActionRequest,
    birth: Option<&crate::program_adapter::incremental::node_insert::NodeCreateBirth>,
    pin_identity: crate::property_pin_birth::PinIdentitySource<'_>,
) -> Result<(), ProjectCommandError> {
    match request.operation.as_str() {
        "blueprint.organize" => {
            let json = argument_text(request, "blueprint.organization")?;
            if json.len() > 1024 * 1024 {
                return Err(invalid_request("organization request exceeds budget"));
            }
            let operation = serde_json::from_str(json).map_err(adapter_error)?;
            crate::organization::apply_organization(editor, &operation).map_err(invalid_request)?;
        }
        "blueprint.node_create" => {
            // This graph-only reducer cannot resolve declaration identities or their signatures.
            if crate::author_commands::has_creation_binding(request) {
                return Err(invalid_request(
                    "bound node creation requires the owning definition",
                ));
            }
            let function_graph = editor
                .nodes
                .iter()
                .any(|node| node.template == NodeTemplate::FunctionEntry);
            let (node, presentation) = planned_node_create(
                registry,
                request,
                function_graph,
                birth.ok_or_else(|| {
                    invalid_request("node_create requires Project preparation context")
                })?,
            )?;
            if editor.node(node.id).is_some() {
                return Err(invalid_request("create request identity already exists"));
            }
            editor.add_node_with_id(
                node.id,
                node.template,
                presentation
                    .as_ref()
                    .map_or(Vec2::ZERO, |p| Vec2::new(p.position[0], p.position[1])),
            );
            if presentation.is_none() {
                editor.presentation.nodes.remove(&node.id);
            }
        }
        "blueprint.node_move" => {
            let node = target_node(request)?;
            let x = argument_number(request, "blueprint.position_x")? as f32;
            let y = argument_number(request, "blueprint.position_y")? as f32;
            if !editor.move_node(node, Vec2::new(x, y)) {
                return Err(invalid_request(format!("node {node} cannot be moved")));
            }
        }
        "blueprint.node_clone" => {
            let source = target_node(request)?;
            let position = editor
                .node(source)
                .ok_or_else(|| invalid_request("Blueprint node does not exist"))?
                .position;
            let x = argument_number(request, "blueprint.position_x")?;
            let y = argument_number(request, "blueprint.position_y")?;
            crate::fragment::validate_coordinate(x)?;
            crate::fragment::validate_coordinate(y)?;
            let payload = crate::copy_blueprint_fragment(editor, &[source])?;
            let inserted = crate::fragment::paste_blueprint_fragment(
                editor,
                &payload,
                x - f64::from(position.x),
                y - f64::from(position.y),
            )?;
            if let Some(clone) = inserted.first().and_then(|id| editor.node_mut(*id)) {
                clone.title.push_str(" Copy");
            }
        }
        "blueprint.nodes_move" => {
            let nodes = argument_nodes(editor, request)?;
            let SemanticValue::List(positions) = argument(request, "blueprint.positions")? else {
                return Err(invalid_request("Blueprint positions must be a list"));
            };
            if positions.len() != nodes.len() {
                return Err(invalid_request(
                    "Each Blueprint node needs exactly one position",
                ));
            }
            // Validate every target before touching even the first node. The same
            // operation is available to GUI, Agent and headless ProjectSession callers.
            let mut updates = std::collections::BTreeMap::new();
            for (id, value) in nodes.into_iter().zip(positions) {
                let SemanticValue::List(point) = value else {
                    return Err(invalid_request("Blueprint position must be [x,y]"));
                };
                let [SemanticValue::Number(x), SemanticValue::Number(y)] = point.as_slice() else {
                    return Err(invalid_request(
                        "Blueprint position must contain two numbers",
                    ));
                };
                crate::fragment::validate_coordinate(*x)?;
                crate::fragment::validate_coordinate(*y)?;
                updates.insert(id, Vec2::new(*x as f32, *y as f32));
            }
            let positions: Vec<_> = updates.into_iter().collect();
            crate::organization::apply_member_move(editor, &positions).map_err(invalid_request)?;
        }
        "blueprint.nodes_delete" => {
            let nodes = argument_nodes(editor, request)?;
            if nodes.iter().any(|id| {
                editor.node(*id).is_some_and(|node| {
                    matches!(
                        node.template,
                        NodeTemplate::FunctionEntry | NodeTemplate::Return
                    )
                })
            }) {
                return Err(invalid_request(
                    "函数入口和返回节点不能删除；请通过函数面板删除整个函数",
                ));
            }
            let selected = nodes.into_iter().collect::<std::collections::BTreeSet<_>>();
            editor.nodes.retain(|node| !selected.contains(&node.id));
            editor.connections.retain(|edge| {
                !selected.contains(&edge.from_node) && !selected.contains(&edge.to_node)
            });
            if editor
                .selected_node
                .is_some_and(|id| selected.contains(&id))
            {
                editor.selected_node = None;
            }
        }
        "blueprint.nodes_duplicate" => {
            let nodes = argument_nodes(editor, request)?;
            let payload = crate::copy_blueprint_fragment(editor, &nodes)?;
            crate::fragment::paste_blueprint_fragment(
                editor,
                &payload,
                argument_number(request, "blueprint.offset_x")?,
                argument_number(request, "blueprint.offset_y")?,
            )?;
        }
        "blueprint.fragment_paste" => {
            crate::fragment::paste_blueprint_fragment(
                editor,
                argument_text(request, "blueprint.payload")?,
                argument_number(request, "blueprint.offset_x")?,
                argument_number(request, "blueprint.offset_y")?,
            )?;
        }
        "blueprint.property_set" => {
            let node = target_node(request)?;
            let property = argument_text(request, "blueprint.property_name")?;
            let value = argument(request, "blueprint.property_value")?;
            if property == "blueprint.flow_outputs" {
                return crate::author_signature::edit_graph_outputs(
                    editor,
                    node,
                    value,
                    &mut |slot| pin_identity.fresh_pin(request, slot),
                );
            }
            if property == "blueprint.math_expression" {
                return crate::author_signature::edit_graph_math_expression(
                    editor,
                    node,
                    value,
                    &mut |slot| pin_identity.fresh_pin(request, slot),
                );
            }
            if property == "blueprint.timeline" {
                return crate::author_signature::edit_graph_timeline(
                    editor,
                    node,
                    value,
                    &mut |slot| pin_identity.fresh_pin(request, slot),
                );
            }
            if property == "blueprint.arguments" {
                let count = crate::author_signature::format_arguments(value)?;
                let previous = editor
                    .node(node)
                    .map(|node| node.pin_ids.clone())
                    .unwrap_or_default();
                if !editor.set_format_text_arguments(node, count) {
                    return Err(invalid_request("arguments require a Format Text node"));
                }
                for (index, pin) in editor
                    .node_mut(node)
                    .expect("checked node")
                    .pin_ids
                    .iter_mut()
                    .enumerate()
                {
                    if !previous.contains(pin) {
                        *pin = confirmed_property_pin(request, index, pin_identity)?;
                    }
                }
                return Ok(());
            }
            let node = editor
                .node_mut(node)
                .ok_or_else(|| invalid_request("Blueprint node does not exist"))?;
            match property {
                "blueprint.title" => node.title = text_value(value)?.to_owned(),
                "blueprint.enabled" => node.enabled = bool_value(value)?,
                "blueprint.width" | "blueprint.height" => {
                    let mut size = [node.size.x, node.size.y];
                    if resize_node(
                        &mut size,
                        node_dimension(property).expect("size field"),
                        value,
                    )? {
                        node.size = Vec2::new(size[0], size[1]);
                        let id = node.id;
                        let layout = crate::NodePresentation {
                            position: [node.position.x, node.position.y],
                            size,
                        };
                        editor.presentation.nodes.insert(id, layout);
                    }
                }

                "blueprint.value" => set_node_value(&mut node.property, value)?,
                "blueprint.print_to_screen"
                | "blueprint.print_to_log"
                | "blueprint.duration"
                | "blueprint.text_color"
                | "blueprint.key"
                | "blueprint.text" => {
                    let NodeProperty::PrintString(settings) = &mut node.property else {
                        return Err(invalid_request("property requires a Print String node"));
                    };
                    match property {
                        "blueprint.print_to_screen" => {
                            settings.print_to_screen = bool_value(value)?
                        }
                        "blueprint.print_to_log" => settings.print_to_log = bool_value(value)?,
                        "blueprint.key" => settings.key = text_value(value)?.into(),
                        "blueprint.text" => settings.text = text_value(value)?.into(),
                        "blueprint.duration" => {
                            let duration = match value {
                                SemanticValue::Number(n) => *n,
                                _ => return Err(invalid_request("duration must be a number")),
                            };
                            blueprint::checked_duration(duration)
                                .map_err(|_| invalid_request("invalid duration"))?;
                            settings.duration = duration;
                        }
                        "blueprint.text_color" => {
                            if let SemanticValue::Text(name) = value {
                                settings.color = crate::PrintStringColor::from_legacy_name(name)
                                    .ok_or_else(|| invalid_request("unknown named color"))?;
                            } else {
                                let rgba = rgba_value(value)?;
                                if settings.color.rgba().map(f32::to_bits) != rgba.map(f32::to_bits)
                                {
                                    settings.color = crate::PrintStringColor::Rgba(rgba);
                                }
                            }
                        }
                        _ => unreachable!(),
                    }
                }
                _ => return Err(invalid_request(format!("unsupported property {property}"))),
            }
        }
        "blueprint.pin_disconnect" => {
            let (node, key) = target_pin(request)?;
            let pin = pin_index(editor, node, &key)?;
            editor
                .disconnect_pin(node, pin)
                .map_err(|error| invalid_request(format!("disconnect rejected: {error:?}")))?;
        }
        "blueprint.pin_connect" => {
            let (from_node, from_key) = target_pin(request)?;
            let target = match argument(request, "blueprint.target_pin")? {
                SemanticValue::Reference(target) => target.as_ref(),
                _ => return Err(invalid_request("target pin must be a semantic reference")),
            };
            let (to_node, to_key) = ref_pin(target)?;
            let from_pin = pin_index(editor, from_node, &from_key)?;
            let to_pin = pin_index(editor, to_node, &to_key)?;
            editor
                .connect(from_node, from_pin, to_node, to_pin)
                .map_err(|error| invalid_request(format!("connection rejected: {error:?}")))?;
        }
        "blueprint.node_delete" => {
            let node = target_node(request)?;
            if editor.node(node).is_some_and(|node| {
                matches!(
                    node.template,
                    NodeTemplate::FunctionEntry | NodeTemplate::Return
                )
            }) {
                return Err(invalid_request(
                    "函数入口和返回节点不能删除；请通过函数面板删除整个函数",
                ));
            }
            editor
                .remove_node(node)
                .ok_or_else(|| invalid_request(format!("node {node} does not exist")))?;
        }
        operation => {
            return Err(invalid_request(format!(
                "unsupported operation {operation}"
            )));
        }
    }
    Ok(())
}

pub(crate) fn argument<'a>(
    request: &'a SemanticActionRequest,
    name: &str,
) -> Result<&'a SemanticValue, ProjectCommandError> {
    request
        .arguments
        .get(name)
        .ok_or_else(|| invalid_request(format!("missing argument {name}")))
}

fn argument_nodes(
    editor: &BlueprintEditor,
    request: &SemanticActionRequest,
) -> Result<Vec<NodeId>, ProjectCommandError> {
    let Some((document, graph)) = crate::parse_graph_target(&request.target) else {
        return Err(invalid_request(
            "Blueprint graph target must use a document path",
        ));
    };
    let SemanticValue::List(values) = argument(request, "blueprint.nodes")? else {
        return Err(invalid_request(
            "Blueprint nodes must be a list of references",
        ));
    };
    if values.is_empty() || values.len() > crate::fragment::MAX_FRAGMENT_NODES {
        return Err(invalid_request(
            "Blueprint selection must contain 1..=4096 nodes",
        ));
    }
    let mut nodes = Vec::with_capacity(values.len());
    let mut seen = std::collections::BTreeSet::new();
    for value in values {
        let SemanticValue::Reference(reference) = value else {
            return Err(invalid_request(
                "Blueprint nodes must contain only references",
            ));
        };
        let id = ref_node(reference)?;
        let expected = crate::node_semantic_ref(document, graph, id);
        if reference.as_ref() != &expected || editor.node(id).is_none() {
            return Err(invalid_request(
                "Blueprint node reference is stale or belongs to another document",
            ));
        }
        if seen.insert(id) {
            nodes.push(id);
        }
    }
    Ok(nodes)
}

pub(crate) fn argument_text<'a>(
    request: &'a SemanticActionRequest,
    name: &str,
) -> Result<&'a str, ProjectCommandError> {
    text_value(argument(request, name)?)
}

pub(crate) fn argument_number(
    request: &SemanticActionRequest,
    name: &str,
) -> Result<f64, ProjectCommandError> {
    match argument(request, name)? {
        SemanticValue::Number(value) => Ok(*value),
        SemanticValue::Integer(value) => Ok(*value as f64),
        _ => Err(invalid_request(format!("argument {name} must be numeric"))),
    }
}

fn text_value(value: &SemanticValue) -> Result<&str, ProjectCommandError> {
    match value {
        SemanticValue::Text(value) => Ok(value),
        _ => Err(invalid_request("value must be text")),
    }
}

fn bool_value(value: &SemanticValue) -> Result<bool, ProjectCommandError> {
    match value {
        SemanticValue::Bool(value) => Ok(*value),
        _ => Err(invalid_request("value must be boolean")),
    }
}

pub(crate) fn node_dimension(property: &str) -> Option<usize> {
    match property {
        "blueprint.width" => Some(0),
        "blueprint.height" => Some(1),
        _ => None,
    }
}

pub(crate) fn resize_node(
    size: &mut [f32; 2],
    axis: usize,
    value: &SemanticValue,
) -> Result<bool, ProjectCommandError> {
    let dimension = node_dimension_value(value).ok_or_else(|| {
        invalid_request("node size must be a finite number greater than 0 and at most 10000000")
    })?;
    let changed = size[axis] != dimension;
    size[axis] = dimension;
    Ok(changed)
}

pub(crate) fn node_dimension_value(value: &SemanticValue) -> Option<f32> {
    let SemanticValue::Number(value) = *value else {
        return None;
    };
    let dimension = value as f32;
    (value <= 10_000_000. && dimension > 0.).then_some(dimension)
}

fn rgba_value(value: &SemanticValue) -> Result<[f32; 4], ProjectCommandError> {
    let SemanticValue::List(values) = value else {
        return Err(invalid_request("color must be an RGBA list"));
    };
    let [red, green, blue, alpha] = values.as_slice() else {
        return Err(invalid_request("color requires four RGBA components"));
    };
    let mut rgba = [0.; 4];
    for (component, value) in rgba.iter_mut().zip([red, green, blue, alpha]) {
        let SemanticValue::Number(value) = value else {
            return Err(invalid_request("color components must be numbers"));
        };
        if !(0. ..=1.).contains(value) {
            return Err(invalid_request(
                "RGBA components must be finite numbers from 0 to 1",
            ));
        }
        *component = *value as f32;
    }
    Ok(rgba)
}

fn set_node_value(
    property: &mut NodeProperty,
    value: &SemanticValue,
) -> Result<(), ProjectCommandError> {
    *property = match (&*property, value) {
        (NodeProperty::Float(_), SemanticValue::Number(value)) => NodeProperty::Float(*value),
        (NodeProperty::Duration(_), SemanticValue::Number(value)) => NodeProperty::Duration(*value),
        (NodeProperty::Integer(_), SemanticValue::Integer(value)) => NodeProperty::Integer(*value),
        (NodeProperty::PrintString(settings), SemanticValue::Text(value)) => {
            let mut settings = settings.clone();
            settings.text = value.clone();
            NodeProperty::PrintString(settings)
        }
        (NodeProperty::Text(_), SemanticValue::Text(value)) => NodeProperty::Text(value.clone()),
        (NodeProperty::Object(_), SemanticValue::Text(value)) => {
            NodeProperty::Object(value.clone())
        }
        (NodeProperty::Boolean(_), SemanticValue::Bool(value)) => NodeProperty::Boolean(*value),
        (NodeProperty::Color(_), SemanticValue::List(_)) => NodeProperty::Color(rgba_value(value)?),
        (NodeProperty::Vector(_), SemanticValue::List(values)) => {
            if values.len() != 3 {
                return Err(invalid_request("vector requires three components"));
            }
            let mut vector = [0.; 3];
            for (index, value) in values.iter().enumerate() {
                let SemanticValue::Number(value) = value else {
                    return Err(invalid_request("vector components must be numbers"));
                };
                if !value.is_finite() {
                    return Err(invalid_request("vector components must be finite"));
                }
                vector[index] = *value;
            }
            NodeProperty::Vector(vector)
        }
        _ => {
            return Err(invalid_request(
                "value does not match the node property type",
            ));
        }
    };
    Ok(())
}

fn target_node(request: &SemanticActionRequest) -> Result<NodeId, ProjectCommandError> {
    ref_node(&request.target)
}

/// One source-aware helper for ordinary and typed property Pin candidates.
pub(crate) fn confirmed_property_pin(
    request: &SemanticActionRequest,
    index: usize,
    identity: crate::property_pin_birth::PinIdentitySource<'_>,
) -> Result<crate::BlueprintPinId, ProjectCommandError> {
    identity.fresh_pin(request, index)
}

fn target_pin(request: &SemanticActionRequest) -> Result<(NodeId, String), ProjectCommandError> {
    ref_pin(&request.target)
}

fn ref_node(reference: &SemanticRef) -> Result<NodeId, ProjectCommandError> {
    crate::parse_node_target(reference)
        .map(|(_, _, node)| node)
        .ok_or_else(|| invalid_request("target is not a complete Blueprint node"))
}
fn ref_pin(reference: &SemanticRef) -> Result<(NodeId, String), ProjectCommandError> {
    crate::parse_pin_target(reference)
        .map(|(_, _, node, pin)| (node, pin.to_string()))
        .ok_or_else(|| invalid_request("target is not a complete Blueprint pin"))
}

fn pin_index(
    editor: &BlueprintEditor,
    node: NodeId,
    key: &str,
) -> Result<usize, ProjectCommandError> {
    editor
        .node(node)
        .and_then(|node| {
            key.parse::<crate::BlueprintPinId>()
                .ok()
                .and_then(|id| node.pin_index(id))
        })
        .ok_or_else(|| invalid_request(format!("pin {node}/{key} does not exist")))
}

fn semantic_name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("built-in Blueprint semantic name is valid")
}

fn invalid_request(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

fn adapter_failure(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::AdapterFailure, message)
}

fn adapter_error(error: impl std::fmt::Display) -> ProjectCommandError {
    adapter_failure(error.to_string())
}
