use cell_project::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult, ProjectErrorCode,
};
use cell_semantics::{
    ActionStatus, SemanticActionRequest, SemanticIdentity, SemanticName, SemanticProvider,
    SemanticRef, SemanticSnapshot, SemanticValue,
};
use db::{AssetId, AssetKind};
use math::Vec2;
use serde::{Deserialize, Serialize};

use crate::{
    BlueprintEditor, BlueprintNode, BlueprintNodeRegistry, BlueprintSemanticAdapter, CanvasView,
    NodeId, NodeProperty, NodeTemplate,
};

const BLUEPRINT_DOCUMENT_SCHEMA_VERSION: u32 = 1;

#[derive(Default)]
pub struct BlueprintProjectAdapter;

impl BlueprintProjectAdapter {
    pub fn new() -> Self {
        Self
    }

    pub fn decode(&self, bytes: &[u8]) -> Result<BlueprintEditor, ProjectCommandError> {
        let document: BlueprintDocument = serde_json::from_slice(bytes).map_err(adapter_error)?;
        if document.schema_version != BLUEPRINT_DOCUMENT_SCHEMA_VERSION {
            return Err(adapter_failure(format!(
                "unsupported Blueprint document schema {}",
                document.schema_version
            )));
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
        for connection in document.connections {
            editor
                .connect(
                    connection.from_node,
                    connection.from_pin,
                    connection.to_node,
                    connection.to_pin,
                )
                .map_err(|error| adapter_failure(format!("invalid connection: {error:?}")))?;
        }
        Ok(editor)
    }

    pub fn encode(&self, editor: &BlueprintEditor) -> Result<Vec<u8>, ProjectCommandError> {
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
            })
            .collect::<Vec<_>>();
        nodes.sort_by_key(|node| node.id);
        let mut connections = editor
            .connections
            .iter()
            .map(|connection| StoredBlueprintConnection {
                from_node: connection.from_node,
                from_pin: connection.from_pin,
                to_node: connection.to_node,
                to_pin: connection.to_pin,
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
        serde_json::to_vec(&BlueprintDocument {
            schema_version: BLUEPRINT_DOCUMENT_SCHEMA_VERSION,
            view_origin: [editor.view.origin.x, editor.view.origin.y],
            view_zoom: editor.view.zoom,
            nodes,
            connections,
        })
        .map_err(adapter_error)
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
}

impl ProjectDomainAdapter for BlueprintProjectAdapter {
    fn domain(&self) -> SemanticName {
        semantic_name("cell.blueprint")
    }

    fn supports(&self, kind: &AssetKind) -> bool {
        matches!(kind, AssetKind::Blueprint)
    }

    fn create_document(&self, _asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        self.encode(&BlueprintEditor::new())
    }

    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if request.dry_run {
            return Err(invalid_request(
                "semantic dry-run must use ProjectCommandRequest.dry_run",
            ));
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
        let after = self.snapshot(asset, revision + 1, &editor)?;
        Ok(ProjectDomainApplyResult {
            bytes: self.encode(&editor)?,
            diff: cell_semantics::diff_complete_snapshots(&before, &after)
                .map_err(adapter_error)?,
            reverse_diff: cell_semantics::diff_complete_snapshots(&after, &before)
                .map_err(adapter_error)?,
        })
    }

    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.decode(bytes).map(|_| ())
    }

    fn validate_commit(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        let editor = self.decode(bytes)?;
        if editor.nodes.is_empty() {
            return Ok(());
        }
        editor
            .compile_runtime_graph()
            .map(|_| ())
            .map_err(|error| adapter_failure(format!("Blueprint compile failed: {error:?}")))
    }
}

pub(crate) fn apply_semantic_request(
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
        "blueprint.property_set" => {
            let node = target_node(request)?;
            let property = argument_text(request, "blueprint.property_name")?;
            let value = argument(request, "blueprint.property_value")?;
            let node = editor
                .node_mut(node)
                .ok_or_else(|| invalid_request("Blueprint node does not exist"))?;
            match property {
                "blueprint.title" => node.title = text_value(value)?.to_owned(),
                "blueprint.enabled" => node.enabled = bool_value(value)?,
                "blueprint.value" => set_node_value(&mut node.property, value)?,
                _ => return Err(invalid_request(format!("unsupported property {property}"))),
            }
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
        (NodeProperty::Text(_), SemanticValue::Text(value)) => NodeProperty::Text(value.clone()),
        (NodeProperty::Object(_), SemanticValue::Text(value)) => {
            NodeProperty::Object(value.clone())
        }
        (NodeProperty::Boolean(_), SemanticValue::Bool(value)) => NodeProperty::Boolean(*value),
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
    let path = reference_path(reference)?;
    let segments = path.split('/').collect::<Vec<_>>();
    if segments.len() == 4 && segments[..3] == ["graph", "main", "node"] {
        return segments[3]
            .parse()
            .map_err(|_| invalid_request("invalid Blueprint node reference"));
    }
    Err(invalid_request("target is not a Blueprint node"))
}

fn ref_pin(reference: &SemanticRef) -> Result<(NodeId, String), ProjectCommandError> {
    let path = reference_path(reference)?;
    let segments = path.split('/').collect::<Vec<_>>();
    if segments.len() == 6 && segments[..3] == ["graph", "main", "node"] && segments[4] == "pin" {
        let node = segments[3]
            .parse()
            .map_err(|_| invalid_request("invalid Blueprint pin node"))?;
        return Ok((node, segments[5].to_owned()));
    }
    Err(invalid_request("target is not a Blueprint pin"))
}

fn reference_path(reference: &SemanticRef) -> Result<&str, ProjectCommandError> {
    match &reference.identity {
        SemanticIdentity::DocumentPath { path, .. } => Ok(path.as_str()),
        _ => Err(invalid_request("Blueprint target must use a document path")),
    }
}

fn pin_index(
    editor: &BlueprintEditor,
    node: NodeId,
    key: &str,
) -> Result<usize, ProjectCommandError> {
    editor
        .node(node)
        .and_then(|node| node.pins().iter().position(|pin| pin.id == key))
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
struct BlueprintDocument {
    schema_version: u32,
    view_origin: [f32; 2],
    view_zoom: f32,
    nodes: Vec<StoredBlueprintNode>,
    connections: Vec<StoredBlueprintConnection>,
}

#[derive(Serialize, Deserialize)]
struct StoredBlueprintNode {
    id: NodeId,
    template: NodeTemplate,
    title: String,
    position: [f32; 2],
    size: [f32; 2],
    enabled: bool,
    property: NodeProperty,
    format_text_arguments: usize,
}

#[derive(Serialize, Deserialize)]
struct StoredBlueprintConnection {
    from_node: NodeId,
    from_pin: usize,
    to_node: NodeId,
    to_pin: usize,
}

#[cfg(test)]
mod contract_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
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
