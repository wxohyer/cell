use cell_project::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult, ProjectErrorCode,
};
use cell_semantics::{
    ActionStatus, SemanticActionRequest, SemanticChange, SemanticDiff, SemanticIdentity,
    SemanticName, SemanticProvider, SemanticRef, SemanticSnapshot, SemanticValue,
};
use db::{AssetId, AssetKind};
use math::Vec2;
use serde::{Deserialize, Serialize};

use crate::{
    BlueprintEditor, BlueprintNode, BlueprintNodeRegistry, BlueprintSemanticAdapter, CanvasView,
    NodeId, NodeProperty, NodeTemplate,
};

const BLUEPRINT_DOCUMENT_SCHEMA_VERSION: u32 = 2;

#[derive(Default)]
pub struct BlueprintProjectAdapter {
    main_events: bool,
    event_outputs: bool,
    definition_authoring: bool,
    public_interfaces: bool,
    reuse: bool,
}

impl BlueprintProjectAdapter {
    /// Opt in to the event data-output writer barrier; existing documents convert only by command.
    pub fn event_output_authoring() -> Self {
        let mut adapter = Self::main_event_authoring();
        adapter.event_outputs = true;
        adapter
    }

    /// Explicit epoch-12 creation and conversion support; legacy constructors remain compatible.
    pub fn main_event_authoring() -> Self {
        let mut adapter = Self::reuse_authoring();
        adapter.main_events = true;
        adapter
    }

    pub fn new() -> Self {
        Self::default()
    }
    pub fn definition_authoring() -> Self {
        Self {
            definition_authoring: true,
            public_interfaces: false,
            reuse: false,
            main_events: false,
            event_outputs: false,
        }
    }
    pub fn public_interface_authoring() -> Self {
        Self {
            definition_authoring: true,
            public_interfaces: true,
            reuse: false,
            main_events: false,
            event_outputs: false,
        }
    }
    pub fn reuse_authoring() -> Self {
        Self {
            definition_authoring: true,
            public_interfaces: true,
            reuse: true,
            main_events: false,
            event_outputs: false,
        }
    }
    pub fn decode_program(
        &self,
        bytes: &[u8],
    ) -> Result<crate::BlueprintProgramDocument, ProjectCommandError> {
        crate::decode_program(bytes)
    }
    pub fn decode_definition(
        &self,
        bytes: &[u8],
    ) -> Result<crate::StandaloneBlueprintDocument, ProjectCommandError> {
        crate::decode_definition(bytes)
    }
    pub fn encode_definition(
        &self,
        document: &crate::StandaloneBlueprintDocument,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        crate::encode_definition(document)
    }
    pub fn decode_graph(
        &self,
        bytes: &[u8],
        requested: Option<crate::GraphTarget>,
    ) -> Result<(crate::GraphTarget, BlueprintEditor), ProjectCommandError> {
        let value: serde_json::Value = serde_json::from_slice(bytes).map_err(adapter_error)?;
        if value["schema_version"].as_u64() == Some(2) {
            if requested.is_some_and(|target| target != crate::GraphTarget::LegacyMain) {
                return Err(invalid_request(
                    "explicit definition graph cannot alias schema 2",
                ));
            }
            return Ok((crate::GraphTarget::LegacyMain, self.decode(bytes)?));
        }
        if value["schema_version"].as_u64() == Some(4) {
            let doc = crate::decode_program(bytes)?;
            let d = doc.attachment.inline_definition().ok_or_else(|| {
                invalid_request("Shared graph must be opened at its actual Library source")
            })?;
            let target = requested.unwrap_or(crate::GraphTarget::Definition {
                definition: d.id,
                graph: doc.main_graph,
            });
            let crate::GraphTarget::Definition { definition, graph } = target else {
                return Err(invalid_request("legacy graph is stale"));
            };
            if definition != d.id {
                return Err(invalid_request("foreign definition"));
            }
            let editor = BlueprintEditor::from_graph_data(
                d.graph(graph)
                    .ok_or_else(|| invalid_request("graph missing"))?,
            )
            .map_err(adapter_error)?;
            return Ok((target, editor));
        }
        let document = crate::decode_definition(bytes)?;
        let target = requested.unwrap_or(crate::GraphTarget::Definition {
            definition: document.behavior.definition.id,
            graph: document.main_graph,
        });
        let crate::GraphTarget::Definition { definition, graph } = target else {
            return Err(invalid_request(
                "legacy graph reference is stale after explicit migration",
            ));
        };
        if definition != document.behavior.definition.id {
            return Err(invalid_request("graph belongs to another definition"));
        }
        let data = document
            .behavior
            .definition
            .graph(graph)
            .ok_or_else(|| invalid_request("graph does not exist"))?;
        let mut editor = BlueprintEditor::from_graph_data(data).map_err(adapter_error)?;
        if let Some(seed) = document
            .legacy_view
            .filter(|_| graph == document.main_graph)
        {
            editor.view.origin = Vec2::new(seed.origin[0], seed.origin[1]);
            editor.view.zoom = seed.zoom;
        }
        Ok((target, editor))
    }

    pub fn decode(&self, bytes: &[u8]) -> Result<BlueprintEditor, ProjectCommandError> {
        if bytes.len() > 32 * 1024 * 1024 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "legacy Blueprint exceeds 32 MiB",
            ));
        }
        let document: BlueprintDocument = serde_json::from_slice(bytes).map_err(adapter_error)?;
        if document.nodes.len() > 4096 || document.connections.len() > 16384 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "legacy Blueprint graph budget exceeded",
            ));
        }
        if document.schema_version != BLUEPRINT_DOCUMENT_SCHEMA_VERSION {
            return Err(adapter_failure(format!(
                "unsupported Blueprint document schema {}",
                document.schema_version
            )));
        }
        if document
            .nodes
            .iter()
            .any(|n| n.template.requires_definition_context() || !n.dynamic_pins.is_empty())
        {
            return Err(invalid_request(
                "program features require explicit schema 3 migration and epoch 9",
            ));
        }
        let nodes = document
            .nodes
            .into_iter()
            .map(|stored| {
                let mut node = BlueprintNode::new(
                    stored.id,
                    stored.template,
                    Vec2::new(stored.position[0], stored.position[1]),
                );
                node.title = stored.title;
                node.size = Vec2::new(stored.size[0], stored.size[1]);
                node.enabled = stored.enabled;
                node.property = stored.property;
                node.format_text_arguments = stored.format_text_arguments;
                node.pin_ids = stored.pins;
                node
            })
            .collect::<Vec<_>>();
        let mut editor = BlueprintEditor::from_document_parts(
            CanvasView {
                origin: Vec2::new(document.view_origin[0], document.view_origin[1]),
                zoom: document.view_zoom,
                ..CanvasView::default()
            },
            nodes,
            Vec::new(),
        );
        validate_identities(&editor)?;
        for connection in document.connections {
            let from_pin = editor
                .node(connection.from_node)
                .and_then(|node| node.pin_index(connection.from_pin))
                .ok_or_else(|| adapter_failure("missing persistent source pin"))?;
            let to_pin = editor
                .node(connection.to_node)
                .and_then(|node| node.pin_index(connection.to_pin))
                .ok_or_else(|| adapter_failure("missing persistent target pin"))?;
            let data_type = editor
                .node(connection.from_node)
                .unwrap()
                .pin(from_pin)
                .unwrap()
                .data_type;
            editor.connections.push(crate::BlueprintConnection {
                from_node: connection.from_node,
                from_pin,
                to_node: connection.to_node,
                to_pin,
                data_type,
            });
        }
        // Validate the entire stored inventory before author connection replacement.
        validate_identities(&editor)?;
        Ok(editor)
    }

    pub fn encode(&self, editor: &BlueprintEditor) -> Result<Vec<u8>, ProjectCommandError> {
        if editor
            .nodes
            .iter()
            .any(|n| n.template.requires_definition_context() || !n.dynamic_pins.is_empty())
        {
            return Err(invalid_request(
                "legacy schema 2 writer cannot store program features; migrate explicitly",
            ));
        }
        validate_identities(editor)?;
        let mut nodes = editor
            .nodes
            .iter()
            .map(|node| StoredBlueprintNode {
                id: node.id,
                template: node.template,
                title: node.title.clone(),
                position: [node.position.x, node.position.y],
                size: [node.size.x, node.size.y],
                enabled: node.enabled,
                property: node.property.clone(),
                format_text_arguments: node.format_text_arguments,
                pins: node.pin_ids.clone(),
                dynamic_pins: node.dynamic_pins.clone(),
            })
            .collect::<Vec<_>>();
        nodes.sort_by_key(|node| node.id);
        let mut connections = editor
            .connections
            .iter()
            .map(|connection| StoredBlueprintConnection {
                from_node: connection.from_node,
                from_pin: editor
                    .node(connection.from_node)
                    .and_then(|node| node.pin_id(connection.from_pin))
                    .expect("validated persistent source pin"),
                to_node: connection.to_node,
                to_pin: editor
                    .node(connection.to_node)
                    .and_then(|node| node.pin_id(connection.to_pin))
                    .expect("validated persistent target pin"),
            })
            .collect::<Vec<_>>();
        connections.sort_by_key(|connection| {
            (
                connection.from_node,
                connection.from_pin,
                connection.to_node,
                connection.to_pin,
            )
        });
        let bytes = serde_json::to_vec_pretty(&BlueprintDocument {
            schema_version: BLUEPRINT_DOCUMENT_SCHEMA_VERSION,
            view_origin: [editor.view.origin.x, editor.view.origin.y],
            view_zoom: editor.view.zoom,
            nodes,
            connections,
        })
        .map_err(adapter_error)?;
        if bytes.len() > 32 * 1024 * 1024 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "Blueprint document exceeds 32 MiB",
            ));
        }
        Ok(bytes)
    }

    /// Build a display projection from an already Applied property command. The
    /// authoritative Project diff must match a full semantic replay; otherwise
    /// the caller reads the author document instead of guessing at the result.
    pub fn replay_confirmed_property(
        &self,
        asset: AssetId,
        revision: u64,
        baseline: &BlueprintEditor,
        request: &SemanticActionRequest,
        confirmed: &SemanticDiff,
    ) -> Option<BlueprintEditor> {
        self.replay_confirmed_property_for_graph(
            asset,
            crate::GraphTarget::LegacyMain,
            revision,
            baseline,
            request,
            confirmed,
        )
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
        if graph != crate::GraphTarget::LegacyMain {
            for node in before.nodes.iter_mut().chain(&mut after.nodes) {
                crate::behavior::normalize_graph_node(node);
            }
        }
        let mut expected = cell_semantics::diff_complete_snapshots(&before, &after).ok()?;
        if graph != crate::GraphTarget::LegacyMain {
            let record = crate::behavior::expected_graph_record_diff(
                asset.into_raw(),
                graph,
                &baseline.to_graph_data().ok()?,
                &projected.to_graph_data().ok()?,
            )
            .ok()?;
            expected.changes.splice(0..0, record.changes);
        }
        (expected == *confirmed).then_some(projected)
    }

    fn snapshot(
        &self,
        asset: AssetId,
        revision: u64,
        editor: &BlueprintEditor,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        Ok(BlueprintSemanticAdapter::new(
            asset.into_raw(),
            revision,
            editor,
            &BlueprintNodeRegistry::new(),
        )
        .complete_snapshot())
    }

    /// Position changes cannot alter pins, connections, runtime values or asset
    /// references. Produce the same exact reversible semantic changes without
    /// projecting every pin and edge into two complete semantic snapshots.
    fn apply_position_change(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainApplyResult>, ProjectCommandError> {
        let single = request.operation.as_str() == "blueprint.node_move";
        if !single && request.operation.as_str() != "blueprint.nodes_move" {
            return Ok(None);
        }
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "Blueprint author revision changed",
            ));
        }
        revision
            .checked_add(1)
            .ok_or_else(|| invalid_request("Blueprint author revision exhausted"))?;
        let mut editor = self.decode(bytes)?;
        let mut updates = std::collections::BTreeMap::<NodeId, Vec2>::new();
        if single {
            let node = target_node(request)?;
            if request.target != node_semantic_ref(asset, node) || editor.node(node).is_none() {
                return Err(invalid_request("Blueprint node target identity is stale"));
            }
            let position = Vec2::new(
                argument_number(request, "blueprint.position_x")? as f32,
                argument_number(request, "blueprint.position_y")? as f32,
            );
            if !position.x.is_finite() || !position.y.is_finite() {
                return Err(invalid_request("Blueprint node position is not finite"));
            }
            updates.insert(node, position);
        } else {
            if request.target
                != SemanticRef::document_path(
                    semantic_name("blueprint.graph"),
                    asset.into_raw(),
                    cell_semantics::SemanticPath::new(crate::GraphTarget::LegacyMain.graph_path())
                        .expect("static path"),
                )
            {
                return Err(invalid_request("Blueprint graph target identity is stale"));
            }
            let nodes = argument_nodes(&editor, request)?;
            let SemanticValue::List(positions) = argument(request, "blueprint.positions")? else {
                return Err(invalid_request("Blueprint positions must be a list"));
            };
            if positions.len() != nodes.len() {
                return Err(invalid_request("Each Blueprint node needs one position"));
            }
            for (node, value) in nodes.into_iter().zip(positions) {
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
                updates.insert(node, Vec2::new(*x as f32, *y as f32));
            }
        }
        let mut changes = Vec::with_capacity(updates.len() * 2);
        let mut reverse = Vec::with_capacity(updates.len() * 2);
        for (id, position) in &updates {
            let before = editor.node(*id).expect("validated target").position;
            for (property, old, new) in [
                ("blueprint.position_x", before.x, position.x),
                ("blueprint.position_y", before.y, position.y),
            ] {
                if old == new {
                    continue;
                }
                let target = node_semantic_ref(asset, *id);
                let property = semantic_name(property);
                let before = SemanticValue::Number(f64::from(old));
                let after = SemanticValue::Number(f64::from(new));
                changes.push(SemanticChange::PropertyChanged {
                    target: target.clone(),
                    property: property.clone(),
                    before: Some(before.clone()),
                    after: Some(after.clone()),
                });
                reverse.push(SemanticChange::PropertyChanged {
                    target,
                    property,
                    before: Some(after),
                    after: Some(before),
                });
            }
        }
        for (id, position) in updates {
            editor.node_mut(id).expect("validated target").position = position;
        }
        editor.selected_node = None;
        Ok(Some(ProjectDomainApplyResult {
            bytes: self.encode(&editor)?,
            diff: cell_semantics::SemanticDiff { changes },
            reverse_diff: cell_semantics::SemanticDiff { changes: reverse },
        }))
    }

    /// Property edits that cannot alter the graph topology only need the
    /// changed node and its pins in the semantic before/after comparison.
    fn apply_property_change(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainApplyResult>, ProjectCommandError> {
        if request.operation.as_str() != "blueprint.property_set"
            || argument_text(request, "blueprint.property_name")? == "blueprint.arguments"
        {
            return Ok(None);
        }
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "Blueprint author revision changed",
            ));
        }
        let next_revision = revision
            .checked_add(1)
            .ok_or_else(|| invalid_request("Blueprint author revision exhausted"))?;
        let node = target_node(request)?;
        let mut editor = self.decode(bytes)?;
        if request.target != node_semantic_ref(asset, node) || editor.node(node).is_none() {
            return Err(invalid_request("Blueprint node target identity is stale"));
        }
        let registry = BlueprintNodeRegistry::new();
        let before = BlueprintSemanticAdapter::new(asset.into_raw(), revision, &editor, &registry)
            .node_family_snapshot(node)
            .ok_or_else(|| invalid_request("Blueprint node does not exist"))?;
        apply_semantic_request(&mut editor, &registry, request)?;
        editor.selected_node = None;
        let after =
            BlueprintSemanticAdapter::new(asset.into_raw(), next_revision, &editor, &registry)
                .node_family_snapshot(node)
                .ok_or_else(|| invalid_request("Blueprint node disappeared"))?;
        Ok(Some(ProjectDomainApplyResult {
            bytes: self.encode(&editor)?,
            diff: cell_semantics::diff_complete_snapshots(&before, &after)
                .map_err(adapter_error)?,
            reverse_diff: cell_semantics::diff_complete_snapshots(&after, &before)
                .map_err(adapter_error)?,
        }))
    }
}

fn node_semantic_ref(asset: AssetId, node: NodeId) -> SemanticRef {
    crate::node_semantic_ref(asset.into_raw(), crate::GraphTarget::LegacyMain, node)
}

impl ProjectDomainAdapter for BlueprintProjectAdapter {
    fn duplicate_document_with_sources(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if document_schema(bytes)? == 4 {
            crate::program_adapter::duplicate_with_sources(
                destination,
                bytes,
                identities,
                descriptors,
            )
        } else {
            self.duplicate_document_with_identities(source, destination, bytes, identities)
        }
    }
    fn prepare_package_document_with_sources(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(invalid_request("Blueprint has no auxiliary package blocks"));
        }
        self.duplicate_document_with_sources(
            source,
            context.identity.asset,
            bytes,
            identities,
            descriptors,
        )
    }
    fn query_source_requirements(
        &self,
        _asset: AssetId,
        bytes: &[u8],
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        if document_schema(bytes)? == 4 {
            crate::program_adapter::source_requirements(bytes, descriptors)
        } else if document_schema(bytes)? == 3 {
            self.validate_relations(_asset, bytes, descriptors)
        } else {
            Ok(cell_project::ProjectDomainRelationCheck::Complete)
        }
    }
    fn action_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        let current = self.query_source_requirements(asset, bytes, descriptors)?;
        let requested = crate::attachment_authoring::requested_attachment_source_requirements(
            request,
            descriptors,
            &crate::StandaloneBehaviorHost,
            Clone::clone,
        )?;
        Ok(crate::public_interface::merge_relation_checks([
            current, requested,
        ]))
    }
    fn query_snapshot_with_sources(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        if document_schema(bytes)? == 4 {
            crate::program_adapter::query(project, asset, bytes, revision, descriptors)
        } else {
            self.query_snapshot_with_project(project, asset, bytes, revision)
        }
    }
    fn apply_action_with_sources(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if document_schema(bytes)? == 4 {
            crate::program_adapter::apply(asset, bytes, revision, request, descriptors)
        } else {
            self.apply_action(asset, bytes, revision, request)
        }
    }
    fn operation_schema(&self) -> Result<cell_project::ProjectDomainSchema, ProjectCommandError> {
        let mut schema = crate::attachment_authoring::attachment_operation_schema();
        if !self.reuse {
            for operation in &mut schema.operations {
                for parameter in &mut operation.action.parameters {
                    if parameter.name.as_str() == "behavior.type" {
                        parameter.schema.kind = Some(cell_semantics::SemanticValueKind::Text);
                        parameter.schema.allowed = [
                            "boolean", "integer", "number", "string", "text", "name", "color",
                            "vector", "object", "handle", "resource", "any",
                        ]
                        .into_iter()
                        .map(|v| SemanticValue::Text(v.into()))
                        .collect();
                    }
                }
            }
        }

        schema
            .operations
            .retain(|operation| operation.action.operation.as_str() != "behavior.remove");
        Ok(schema)
    }
    fn query_snapshot_with_project(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        if document_schema(bytes)? == 4 {
            return crate::program_adapter::query(
                project,
                asset,
                bytes,
                revision,
                &Default::default(),
            );
        }
        let mut snapshot = self.query_snapshot(asset, bytes, revision)?;
        if document_schema(bytes)? == 3 {
            let document = crate::decode_definition(bytes)?;
            crate::public_interface::enrich_public_interface_query(
                &mut snapshot,
                project.into_raw(),
                asset.into_raw(),
                &document.behavior.definition,
            );
        }
        Ok(snapshot)
    }
    fn query_snapshot(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        if document_schema(bytes)? == 4 {
            let doc = crate::decode_program(bytes)?;
            let mut snapshot = crate::program_adapter::snapshot(asset, revision, &doc, None)?;
            crate::behavior::prune_behavior_snapshot_for_query(&mut snapshot);
            return Ok(snapshot);
        }
        if document_schema(bytes)? == 3 {
            let mut snapshot =
                definition_snapshot(asset, revision, &crate::decode_definition(bytes)?)?;
            crate::behavior::prune_behavior_snapshot_for_query(&mut snapshot);
            return Ok(snapshot);
        }
        let mut snapshot = self.snapshot(asset, revision, &self.decode(bytes)?)?;
        let schema = crate::semantics::project_operation_schema();
        for node in &mut snapshot.nodes {
            node.affordances = node
                .affordances
                .iter()
                .filter_map(|action| {
                    schema
                        .operations
                        .iter()
                        .find(|op| op.action.operation == action.operation)
                        .map(|op| op.action.clone())
                })
                .collect();
        }
        Ok(snapshot)
    }

    fn minimum_project_epoch(&self) -> u32 {
        if self.event_outputs {
            return 13;
        }
        if self.main_events {
            return 12;
        }
        if self.reuse {
            11
        } else if self.public_interfaces {
            10
        } else if self.definition_authoring {
            9
        } else {
            3
        }
    }
    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        match document_schema(bytes)? {
            1 | 2 => Ok(3),
            4 => {
                let doc = crate::decode_program(bytes)?;
                Ok(doc
                    .attachment
                    .inline_definition()
                    .map(crate::required_behavior_epoch)
                    .unwrap_or(11)
                    .max(11))
            }
            3 => {
                let doc = crate::decode_definition(bytes)?;
                Ok(crate::required_behavior_epoch(&doc.behavior.definition))
            }
            _ => Err(invalid_request("unsupported Blueprint schema")),
        }
    }
    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        _asset: AssetId,
        bytes: &[u8],
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        if document_schema(bytes)? == 4 {
            return crate::program_adapter::relations(bytes, descriptors);
        }
        if document_schema(bytes)? != 3 {
            self.decode(bytes)?;
            return Ok(cell_project::ProjectDomainRelationCheck::Complete);
        }
        let document = crate::decode_definition(bytes)?;
        crate::public_interface::validate_interface_imports(
            &document.behavior,
            descriptors,
            Clone::clone,
        )
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<cell_project::ProjectDomainAssetReference>, ProjectCommandError> {
        if document_schema(bytes)? == 4 {
            return crate::program_adapter::references(bytes);
        }
        if document_schema(bytes)? != 3 {
            self.decode(bytes)?;
            return Ok(Vec::new());
        }
        let document = crate::decode_definition(bytes)?;
        Ok(document.behavior.slot.resources.into_values().collect())
    }

    fn domain(&self) -> SemanticName {
        semantic_name("cell.blueprint")
    }

    fn supports(&self, kind: &AssetKind) -> bool {
        matches!(kind, AssetKind::Blueprint)
    }

    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        if self.reuse {
            return if self.main_events {
                crate::program_adapter::empty_in_main_event_mode(asset)
            } else {
                crate::program_adapter::empty(asset)
            };
        }
        if self.definition_authoring {
            return crate::encode_definition(&crate::definition_document::empty_definition(
                asset.into_raw(),
            ));
        }
        self.encode(&BlueprintEditor::new())
    }

    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if document_schema(bytes)? == 4 {
            return crate::program_adapter::apply(
                asset,
                bytes,
                revision,
                request,
                &Default::default(),
            );
        }
        if document_schema(bytes)? == 3 {
            let mut document = crate::decode_definition(bytes)?;
            if request.operation.as_str() == "behavior.remove" {
                return Err(invalid_request(
                    "standalone Blueprint owns its definition; delete the asset through Project Command",
                ));
            }
            let before = (request.operation.as_str() == "behavior.graph_delete")
                .then(|| definition_snapshot(asset, revision, &document))
                .transpose()?;
            let result = crate::behavior::apply_behavior_request(
                asset.into_raw(),
                revision,
                Some(&document.behavior),
                request,
                &crate::StandaloneBehaviorHost,
            )?;
            document.behavior = result
                .behavior
                .ok_or_else(|| invalid_request("standalone behavior cannot be removed"))?;
            if document
                .behavior
                .definition
                .graph(document.main_graph)
                .is_none()
            {
                document.main_graph = document
                    .behavior
                    .definition
                    .graphs
                    .first()
                    .ok_or_else(|| {
                        invalid_request("standalone Blueprint must retain a main graph")
                    })?
                    .id;
                document.legacy_view = None;
            }
            let bytes = crate::encode_definition(&document)?;
            if let Some(before) = before {
                let after = definition_snapshot(
                    asset,
                    revision
                        .checked_add(1)
                        .ok_or_else(|| invalid_request("revision exhausted"))?,
                    &document,
                )?;
                return Ok(ProjectDomainApplyResult {
                    bytes,
                    diff: cell_semantics::diff_complete_snapshots(&before, &after)
                        .map_err(adapter_error)?,
                    reverse_diff: cell_semantics::diff_complete_snapshots(&after, &before)
                        .map_err(adapter_error)?,
                });
            }
            return Ok(ProjectDomainApplyResult {
                bytes,
                diff: result.diff,
                reverse_diff: result.reverse_diff,
            });
        }
        if request.operation.as_str().starts_with("behavior.") {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "NeedsMigration: Blueprint schema 2 must explicitly migrate before behavior authoring",
            ));
        }
        cell_project::validate_domain_request(
            &crate::semantics::project_operation_schema(),
            request,
        )?;
        if request.dry_run {
            return Err(invalid_request(
                "semantic dry-run must use ProjectCommandRequest.dry_run",
            ));
        }
        if let Some(applied) = self.apply_position_change(asset, bytes, revision, request)? {
            return Ok(applied);
        }
        if let Some(applied) = self.apply_property_change(asset, bytes, revision, request)? {
            return Ok(applied);
        }
        let mut editor = self.decode(bytes)?;
        let registry = BlueprintNodeRegistry::new();
        let validation =
            BlueprintSemanticAdapter::new(asset.into_raw(), revision, &editor, &registry)
                .validate_action(request)
                .map_err(adapter_error)?;
        match validation.status {
            ActionStatus::Validated => {}
            ActionStatus::Conflict => {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    diagnostic_message(&validation),
                ));
            }
            _ => {
                return Err(invalid_request(diagnostic_message(&validation)));
            }
        }
        let before = self.snapshot(asset, revision, &editor)?;
        apply_semantic_request(&mut editor, &registry, request)?;
        // Author diffs describe persistent state; model helpers may also adjust a view selection.
        editor.selected_node = None;
        let after = self.snapshot(asset, revision + 1, &editor)?;
        Ok(ProjectDomainApplyResult {
            bytes: self.encode(&editor)?,
            diff: cell_semantics::diff_complete_snapshots(&before, &after)
                .map_err(adapter_error)?,
            reverse_diff: cell_semantics::diff_complete_snapshots(&after, &before)
                .map_err(adapter_error)?,
        })
    }

    fn duplicate_document(
        &self,
        _source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        _assets: &std::collections::BTreeMap<AssetId, AssetId>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if document_schema(bytes)? == 3 {
            return self.duplicate_document_with_identities(
                _source,
                destination,
                bytes,
                &cell_project::ProjectDocumentIdentityMap {
                    destination_project: None,
                    assets: _assets.clone(),
                    revisions: Default::default(),
                },
            );
        }
        let mut editor = self.decode(bytes)?;
        let ids = cell_id::NamespacedIdGenerator::new(*destination.as_raw());
        let mapping: std::collections::BTreeMap<NodeId, NodeId> = editor
            .nodes
            .iter()
            .map(|node| {
                (
                    node.id,
                    ids.derive(format!("blueprint/copy/node/{}", node.id)),
                )
            })
            .collect();
        for node in &mut editor.nodes {
            node.id = mapping[&node.id];
            node.pin_ids = node
                .pin_ids
                .iter()
                .map(|id| ids.derive(format!("blueprint/copy/pin/{id}")))
                .collect();
        }
        for connection in &mut editor.connections {
            connection.from_node = mapping[&connection.from_node];
            connection.to_node = mapping[&connection.to_node];
        }
        editor.selected_node = None;
        self.encode(&editor)
    }

    fn duplicate_document_with_identities(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if document_schema(bytes)? == 4 {
            return crate::program_adapter::duplicate(destination, bytes, identities);
        }
        if document_schema(bytes)? != 3 {
            return self.duplicate_document(source, destination, bytes, &identities.assets);
        }
        let mut document = crate::decode_definition(bytes)?;
        let map = crate::BehaviorIdentityMap::for_namespace(
            destination.into_raw(),
            &document.behavior.definition,
        )
        .map_err(adapter_error)?;
        document.main_graph = map.graphs[&document.main_graph];
        document.behavior = crate::behavior::remap_embedded_behavior(
            &document.behavior,
            &map,
            |resource| {
                let identity = identities.remap(cell_project::ImportAssetIdentity {
                    asset: resource.asset,
                    revision: resource.pinned_revision,
                })?;
                Ok(cell_project::ProjectDomainAssetReference {
                    asset: identity.asset,
                    pinned_revision: identity.revision,
                    expected_kind: resource.expected_kind.clone(),
                })
            },
            |target| match *target {},
        )?;
        for value in document.behavior.slot.initial_values.values_mut() {
            crate::public_interface::remap_imported_literal(
                value,
                &document.behavior.definition,
                identities,
            )?;
        }
        crate::public_interface::remap_interface_imports(
            &mut document.behavior.definition,
            identities,
        )?;
        crate::encode_definition(&document)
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
    fn prepare_package_document(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
        assets: &std::collections::BTreeMap<AssetId, cell_project::ImportAssetIdentity>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let references = self.referenced_assets(bytes)?;
        let mut pins = std::collections::BTreeMap::<
            AssetId,
            std::collections::BTreeSet<db::AssetRevisionId>,
        >::new();
        for reference in &references {
            if assets.contains_key(&reference.asset) {
                if let Some(revision) = reference.pinned_revision {
                    pins.entry(reference.asset).or_default().insert(revision);
                }
            }
        }
        if pins.values().any(|versions| versions.len() > 1) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "legacy package map cannot collapse multiple exact source revisions",
            ));
        }
        let identities = cell_project::ProjectDocumentIdentityMap {
            destination_project: context.destination_project,
            assets: assets
                .iter()
                .map(|(source, target)| (*source, target.asset))
                .collect(),
            revisions: references
                .iter()
                .filter_map(|reference| {
                    Some((
                        (reference.asset, reference.pinned_revision?),
                        assets.get(&reference.asset)?.revision?,
                    ))
                })
                .collect(),
        };
        self.prepare_package_document_with_identities(source, bytes, context, &identities)
    }

    fn migrate_document(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<cell_project::ProjectDomainMigration>, ProjectCommandError> {
        if self.reuse {
            return crate::program_adapter::migrate(asset, bytes);
        }
        if document_schema(bytes)? == 3 {
            crate::decode_definition(bytes)?;
            return Ok(None);
        }
        if document_schema(bytes)? == 2 {
            let editor = self.decode(bytes)?;
            let mut document = crate::definition_document::empty_definition(asset.into_raw());
            let graph = document.main_graph;
            document.behavior.definition.graphs[0].data =
                editor.to_graph_data().map_err(adapter_error)?;
            document.legacy_view = Some(crate::LegacyViewSeed {
                origin: [editor.view.origin.x, editor.view.origin.y],
                zoom: editor.view.zoom,
            });
            // Stable old nodes/pins survive; only definition/graph addresses are introduced.
            let target = crate::GraphTarget::Definition {
                definition: document.behavior.definition.id,
                graph,
            };
            let mut identity_map =
                std::collections::BTreeMap::from([("graph/main".into(), target.graph_path())]);
            for node in &editor.nodes {
                identity_map.insert(
                    crate::GraphTarget::LegacyMain.node_path(node.id),
                    target.node_path(node.id),
                );
                for index in 0..node.pin_count() {
                    let pin = node.pin_id(index).expect("validated pin");
                    identity_map.insert(
                        crate::GraphTarget::LegacyMain.pin_path(node.id, pin),
                        target.pin_path(node.id, pin),
                    );
                }
            }
            return Ok(Some(cell_project::ProjectDomainMigration {
                from_schema: 2,
                to_schema: 3,
                bytes: crate::encode_definition(&document)?,
                identity_map,
            }));
        }
        let mut value: serde_json::Value = serde_json::from_slice(bytes).map_err(adapter_error)?;
        if value["schema_version"].as_u64() == Some(2) {
            self.decode(bytes)?;
            return Ok(None);
        }
        if value["schema_version"].as_u64() != Some(1) {
            return Err(adapter_failure(
                "unsupported Blueprint migration source schema",
            ));
        }
        let ids = cell_id::NamespacedIdGenerator::new(*asset.as_raw());
        let mut nodes = std::collections::BTreeMap::<u64, BlueprintNode>::new();
        let mut identity_map = std::collections::BTreeMap::new();
        for stored in value["nodes"]
            .as_array_mut()
            .ok_or_else(|| adapter_failure("legacy Blueprint nodes must be an array"))?
        {
            let old = stored["id"]
                .as_u64()
                .ok_or_else(|| adapter_failure("invalid legacy Blueprint node ID"))?;
            let id: NodeId = ids.derive(format!("blueprint/migration/v1/node/{old}"));
            let template: NodeTemplate =
                serde_json::from_value(stored["template"].clone()).map_err(adapter_error)?;
            let mut node = BlueprintNode::new(id, template, Vec2::ZERO);
            node.format_text_arguments = stored["format_text_arguments"]
                .as_u64()
                .and_then(|value| usize::try_from(value).ok())
                .unwrap_or(1);
            if template == NodeTemplate::FormatText
                && !(1..=8).contains(&node.format_text_arguments)
            {
                return Err(adapter_failure("invalid legacy Format Text argument count"));
            }
            let node_ids = cell_id::NamespacedIdGenerator::new(*id.as_raw());
            node.pin_ids = node
                .pins()
                .iter()
                .map(|pin| node_ids.derive(format!("pin/{}", pin.id)))
                .collect();
            identity_map.insert(
                format!("graph/main/node/{old}"),
                format!("graph/main/node/{id}"),
            );
            for (index, pin) in node.pins().iter().enumerate() {
                identity_map.insert(
                    format!("graph/main/node/{old}/pin/{}", pin.id),
                    format!("graph/main/node/{id}/pin/{}", node.pin_ids[index]),
                );
            }
            stored["id"] = serde_json::to_value(id).map_err(adapter_error)?;
            stored["pins"] = serde_json::to_value(&node.pin_ids).map_err(adapter_error)?;
            if nodes.insert(old, node).is_some() {
                return Err(adapter_failure("duplicate legacy Blueprint node ID"));
            }
        }
        for connection in value["connections"]
            .as_array_mut()
            .ok_or_else(|| adapter_failure("legacy connections must be an array"))?
        {
            for (node_key, pin_key) in [("from_node", "from_pin"), ("to_node", "to_pin")] {
                let old = connection[node_key]
                    .as_u64()
                    .ok_or_else(|| adapter_failure("invalid legacy wire node"))?;
                let index = connection[pin_key]
                    .as_u64()
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or_else(|| adapter_failure("invalid legacy wire pin"))?;
                let node = nodes
                    .get(&old)
                    .ok_or_else(|| adapter_failure("missing legacy wire node"))?;
                let pin = node
                    .pin_id(index)
                    .ok_or_else(|| adapter_failure("missing legacy wire pin"))?;
                connection[node_key] = serde_json::to_value(node.id).map_err(adapter_error)?;
                connection[pin_key] = serde_json::to_value(pin).map_err(adapter_error)?;
            }
        }
        value["schema_version"] = 2.into();
        let document = self.decode(&serde_json::to_vec(&value).map_err(adapter_error)?)?;
        Ok(Some(cell_project::ProjectDomainMigration {
            from_schema: 1,
            to_schema: 2,
            bytes: self.encode(&document)?,
            identity_map,
        }))
    }

    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if document_schema(bytes)? == 4 {
            return crate::decode_program(bytes).map(|_| ());
        }
        if document_schema(bytes)? == 3 {
            return crate::decode_definition(bytes).map(|_| ());
        }
        self.decode(bytes).map(|_| ())
    }

    fn validate_commit(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        // A saved author graph may be incomplete. Decode checks persistent identities,
        // properties and every connection; executable control flow is checked only
        // when the user runs/compiles the Blueprint.
        self.validate_document(bytes)
    }
}

fn document_schema(bytes: &[u8]) -> Result<u32, ProjectCommandError> {
    if bytes.len() > 32 * 1024 * 1024 {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "Blueprint exceeds 32 MiB",
        ));
    }
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(adapter_error)?;
    value
        .get("schema_version")
        .and_then(|value| value.as_u64())
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| invalid_request("Blueprint schema version is missing"))
}
fn definition_snapshot(
    asset: AssetId,
    revision: u64,
    document: &crate::StandaloneBlueprintDocument,
) -> Result<SemanticSnapshot, ProjectCommandError> {
    let mut snapshot = crate::behavior::shared_behavior_snapshot(
        asset.into_raw(),
        revision,
        Some(&document.behavior),
        &crate::StandaloneBehaviorHost,
    )?;
    let root = snapshot
        .nodes
        .iter_mut()
        .find(|node| node.reference == crate::behavior::behavior_owner_ref(asset.into_raw()))
        .expect("behavior root");
    root.affordances
        .retain(|action| action.operation.as_str() != "behavior.remove");
    root.properties.insert(
        semantic_name("blueprint.main_graph"),
        cell_semantics::SemanticProperty {
            value: SemanticValue::Text(document.main_graph.to_string()),
            mutable: false,
            sensitive: false,
        },
    );
    root.properties.insert(
        semantic_name("blueprint.legacy_view"),
        cell_semantics::SemanticProperty {
            value: SemanticValue::Text(
                serde_json::to_string(&document.legacy_view).map_err(adapter_error)?,
            ),
            mutable: false,
            sensitive: false,
        },
    );
    snapshot.canonicalize();
    Ok(snapshot)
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

pub(crate) fn apply_semantic_request(
    editor: &mut BlueprintEditor,
    registry: &BlueprintNodeRegistry,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    let SemanticIdentity::DocumentPath { document, .. } = request.target.identity else {
        return Err(invalid_request("Blueprint target must use a document path"));
    };
    apply_semantic_request_for_graph(
        editor,
        registry,
        document,
        crate::GraphTarget::LegacyMain,
        request,
    )
}

/// Shared pure author reducer for one explicitly scoped graph. Publication belongs to its owner Adapter.
pub fn apply_semantic_request_for_graph(
    editor: &mut BlueprintEditor,
    registry: &BlueprintNodeRegistry,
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
            .map(|(owner, target)| (owner, target))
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
    let mut count = 0;
    for value in request.arguments.values() {
        arguments(value, document, graph, 0, &mut count)?;
    }
    if graph == crate::GraphTarget::LegacyMain
        && request.operation.as_str() == "blueprint.node_create"
    {
        let kind = argument_text(request, "blueprint.node_kind")?;
        if registry
            .definitions()
            .iter()
            .find(|d| d.kind.as_str() == kind)
            .is_some_and(|d| d.template.requires_definition_context())
        {
            return Err(invalid_request(
                "program nodes require explicit definition migration (epoch 9)",
            ));
        }
    }
    let mut candidate = editor.clone();
    apply_scoped_reducer(&mut candidate, registry, request)?;
    *editor = candidate;
    Ok(())
}

fn apply_scoped_reducer(
    editor: &mut BlueprintEditor,
    registry: &BlueprintNodeRegistry,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    match request.operation.as_str() {
        "blueprint.node_create" => {
            let kind = argument_text(request, "blueprint.node_kind")?;
            let kind = SemanticName::new(kind).map_err(adapter_error)?;
            let template = registry
                .find_kind(&kind)
                .ok_or_else(|| invalid_request(format!("unknown Blueprint node kind {kind}")))?
                .template;
            let x = argument_number(request, "blueprint.position_x")? as f32;
            let y = argument_number(request, "blueprint.position_y")? as f32;
            editor.add_node(template, Vec2::new(x, y));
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
            for node in &mut editor.nodes {
                if let Some(position) = updates.get(&node.id) {
                    node.position = *position;
                }
            }
        }
        "blueprint.nodes_delete" => {
            let nodes = argument_nodes(editor, request)?;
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
            if property == "blueprint.arguments" {
                let count = match value {
                    SemanticValue::Number(number)
                        if number.is_finite()
                            && number.fract() == 0.
                            && (1.0..=8.0).contains(number) =>
                    {
                        *number as usize
                    }
                    SemanticValue::Integer(number) if (1..=8).contains(number) => *number as usize,
                    _ => {
                        return Err(invalid_request(
                            "Format Text arguments must be an integer from 1 to 8",
                        ));
                    }
                };
                if !editor.set_format_text_arguments(node, count) {
                    return Err(invalid_request("arguments require a Format Text node"));
                }
                return Ok(());
            }
            let node = editor
                .node_mut(node)
                .ok_or_else(|| invalid_request("Blueprint node does not exist"))?;
            match property {
                "blueprint.title" => node.title = text_value(value)?.to_owned(),
                "blueprint.enabled" => node.enabled = bool_value(value)?,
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
                            blueprint::execution::checked_duration(duration)
                                .map_err(|_| invalid_request("invalid duration"))?;
                            settings.duration = duration;
                        }
                        "blueprint.text_color" => {
                            settings.color = match text_value(value)? {
                                "cyan" => crate::PrintStringColor::Cyan,
                                "yellow" => crate::PrintStringColor::Yellow,
                                "red" => crate::PrintStringColor::Red,
                                "white" => crate::PrintStringColor::White,
                                _ => {
                                    return Err(invalid_request(
                                        "color must be cyan, yellow, red, or white",
                                    ));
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
        .get(&semantic_name(name))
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

fn argument_text<'a>(
    request: &'a SemanticActionRequest,
    name: &str,
) -> Result<&'a str, ProjectCommandError> {
    text_value(argument(request, name)?)
}

fn argument_number(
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
        (NodeProperty::Color(_), SemanticValue::List(values)) => {
            if values.len() != 4 {
                return Err(invalid_request("color requires four RGBA components"));
            }
            let mut rgba = [0.; 4];
            for (index, value) in values.iter().enumerate() {
                let SemanticValue::Number(value) = value else {
                    return Err(invalid_request("color components must be numbers"));
                };
                if !value.is_finite() || !(0. ..=1.).contains(value) {
                    return Err(invalid_request(
                        "RGBA components must be finite numbers from 0 to 1",
                    ));
                }
                rgba[index] = *value as f32;
            }
            NodeProperty::Color(rgba)
        }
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

fn diagnostic_message(result: &cell_semantics::SemanticActionResult) -> String {
    result.diagnostics.first().map_or_else(
        || format!("semantic action is {:?}", result.status),
        |value| value.message.clone(),
    )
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

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BlueprintDocument {
    schema_version: u32,
    view_origin: [f32; 2],
    view_zoom: f32,
    nodes: Vec<StoredBlueprintNode>,
    connections: Vec<StoredBlueprintConnection>,
}

type StoredBlueprintNode = crate::NodeData;
type StoredBlueprintConnection = crate::ConnectionData;

#[cfg(test)]
mod contract_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn local_property_diff_matches_complete_graph_diff() {
        let mut ids = SequenceIdGenerator::new(520);
        let asset: AssetId = ids.generate();
        let adapter = BlueprintProjectAdapter::new();
        let mut source = BlueprintEditor::new();
        let text = source.add_node(NodeTemplate::Text, Vec2::ZERO);
        let print = source.add_node(NodeTemplate::PrintString, Vec2::new(100., 0.));
        let bytes = adapter.encode(&source).unwrap();
        for (node, name, value) in [
            (
                text,
                "blueprint.value",
                SemanticValue::Text("Updated".into()),
            ),
            (text, "blueprint.title", SemanticValue::Text("Label".into())),
            (text, "blueprint.enabled", SemanticValue::Bool(false)),
            (
                print,
                "blueprint.text",
                SemanticValue::Text("Output".into()),
            ),
            (
                print,
                "blueprint.print_to_screen",
                SemanticValue::Bool(false),
            ),
            (print, "blueprint.print_to_log", SemanticValue::Bool(false)),
            (print, "blueprint.duration", SemanticValue::Number(4.)),
            (
                print,
                "blueprint.text_color",
                SemanticValue::Text("red".into()),
            ),
            (print, "blueprint.key", SemanticValue::Text("Event".into())),
        ] {
            let request = SemanticActionRequest {
                request_id: ids.generate(),
                target: node_semantic_ref(asset, node),
                operation: semantic_name("blueprint.property_set"),
                arguments: [
                    (
                        semantic_name("blueprint.property_name"),
                        SemanticValue::Text(name.into()),
                    ),
                    (semantic_name("blueprint.property_value"), value),
                ]
                .into(),
                expected_revision: Some(0),
                dry_run: false,
            };
            let actual = adapter.apply_action(asset, &bytes, 0, &request).unwrap();
            let before_editor = adapter.decode(&bytes).unwrap();
            let before = adapter.snapshot(asset, 0, &before_editor).unwrap();
            let mut after_editor = before_editor.clone();
            apply_semantic_request(&mut after_editor, &BlueprintNodeRegistry::new(), &request)
                .unwrap();
            after_editor.selected_node = None;
            let after = adapter.snapshot(asset, 1, &after_editor).unwrap();
            assert_eq!(
                actual.diff,
                cell_semantics::diff_complete_snapshots(&before, &after).unwrap(),
                "{name}"
            );
            assert_eq!(
                actual.reverse_diff,
                cell_semantics::diff_complete_snapshots(&after, &before).unwrap(),
                "{name}"
            );
        }
    }

    #[test]
    fn property_display_replay_rejects_incomplete_author_diff() {
        let mut ids = SequenceIdGenerator::new(430);
        let asset: AssetId = ids.generate();
        let mut editor = BlueprintEditor::new();
        let node = editor.add_node(NodeTemplate::Text, Vec2::ZERO);
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: node_semantic_ref(asset, node),
            operation: semantic_name("blueprint.property_set"),
            arguments: [
                (
                    semantic_name("blueprint.property_name"),
                    SemanticValue::Text("blueprint.value".into()),
                ),
                (
                    semantic_name("blueprint.property_value"),
                    SemanticValue::Text("Changed".into()),
                ),
            ]
            .into(),
            expected_revision: Some(0),
            dry_run: false,
        };
        let adapter = BlueprintProjectAdapter::new();
        assert!(
            adapter
                .replay_confirmed_property(
                    asset,
                    0,
                    &editor,
                    &request,
                    &SemanticDiff { changes: vec![] },
                )
                .is_none()
        );
    }

    #[test]
    fn authoritative_diff_is_not_limited_by_public_query_pages() {
        for count in [300, 2200] {
            let mut ids = SequenceIdGenerator::new(100);
            let asset: AssetId = ids.generate();
            let adapter = BlueprintProjectAdapter::new();
            let mut editor = BlueprintEditor::new();
            for _ in 0..count {
                editor.add_node(NodeTemplate::Float, Vec2::ZERO);
            }
            let full = adapter.snapshot(asset, 0, &editor).unwrap();
            assert!(full.nodes.len() > count * 2);
            let registry = BlueprintNodeRegistry::new();
            let page = BlueprintSemanticAdapter::new(asset.into_raw(), 0, &editor, &registry)
                .snapshot(&cell_semantics::SemanticQuery::default())
                .unwrap();
            assert_eq!(page.nodes.len(), 256);
            let target = full
                .nodes
                .iter()
                .rev()
                .find(|node| {
                    node.reference.kind.as_str() == "blueprint.node"
                        && !page.nodes.iter().any(|p| p.reference == node.reference)
                })
                .unwrap();
            let request = SemanticActionRequest {
                request_id: ids.generate(),
                target: target.reference.clone(),
                operation: semantic_name("blueprint.node_move"),
                arguments: [
                    (
                        semantic_name("blueprint.position_x"),
                        SemanticValue::Number(400.0),
                    ),
                    (
                        semantic_name("blueprint.position_y"),
                        SemanticValue::Number(500.0),
                    ),
                ]
                .into(),
                expected_revision: Some(0),
                dry_run: false,
            };
            let before = adapter.encode(&editor).unwrap();
            let applied = adapter.apply_action(asset, &before, 0, &request).unwrap();
            assert_ne!(applied.bytes, before);
            assert!(!applied.diff.changes.is_empty());
            assert!(!applied.reverse_diff.changes.is_empty());
        }
    }
}
