use std::collections::{BTreeMap, BTreeSet};

use cell_project::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult, ProjectErrorCode,
};
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticDiff, SemanticIdentity, SemanticName,
    SemanticNode, SemanticOrigin, SemanticPath, SemanticProperty, SemanticRef, SemanticRelation,
    SemanticSnapshot, SemanticState, SemanticValue,
};
use db::{AssetId, AssetKind};
use math::Vec2;
use serde::{Deserialize, Serialize};

use crate::{EditorDocument, NodeId, UiNode, WidgetKind};

const UI_DOCUMENT_SCHEMA_VERSION: u32 = 1;

#[derive(Default)]
pub struct UiProjectAdapter;

impl UiProjectAdapter {
    pub fn new() -> Self {
        Self
    }

    pub fn encode(&self, document: &EditorDocument) -> Result<Vec<u8>, ProjectCommandError> {
        let nodes = document
            .nodes
            .values()
            .map(|node| StoredUiNode {
                id: node.id.0,
                kind: node.kind,
                name: node.name.clone(),
                text: node.text.clone(),
                position: [node.position.x, node.position.y],
                size: [node.size.x, node.size.y],
                visible: node.visible,
                children: node.children.iter().map(|child| child.0).collect(),
                attributes: node.attributes.clone(),
            })
            .collect();
        serde_json::to_vec(&StoredUiDocument {
            schema_version: UI_DOCUMENT_SCHEMA_VERSION,
            title: document.title.clone(),
            root: document.root.0,
            stylesheet: document.stylesheet.clone(),
            nodes,
        })
        .map_err(adapter_error)
    }

    pub fn decode(&self, bytes: &[u8]) -> Result<EditorDocument, ProjectCommandError> {
        let stored: StoredUiDocument = serde_json::from_slice(bytes).map_err(adapter_error)?;
        if stored.schema_version != UI_DOCUMENT_SCHEMA_VERSION {
            return Err(adapter_failure(format!(
                "unsupported UI document schema {}",
                stored.schema_version
            )));
        }
        let nodes = stored
            .nodes
            .into_iter()
            .map(|node| {
                let id = NodeId(node.id);
                (
                    id,
                    UiNode {
                        id,
                        kind: node.kind,
                        name: node.name,
                        text: node.text,
                        position: Vec2::new(node.position[0], node.position[1]),
                        size: Vec2::new(node.size[0], node.size[1]),
                        visible: node.visible,
                        children: node.children.into_iter().map(NodeId).collect(),
                        attributes: node.attributes,
                    },
                )
            })
            .collect::<BTreeMap<_, _>>();
        if !nodes.contains_key(&NodeId(stored.root)) {
            return Err(adapter_failure("UI document root is missing"));
        }
        let document = EditorDocument::from_document_parts(
            stored.title,
            NodeId(stored.root),
            nodes,
            stored.stylesheet,
        );
        validate_hierarchy(&document)?;
        Ok(document)
    }

    fn snapshot(
        &self,
        asset: AssetId,
        revision: u64,
        document: &EditorDocument,
    ) -> SemanticSnapshot {
        let mut snapshot = SemanticSnapshot::new(name("cell.ui"), revision);
        snapshot.nodes = document
            .nodes
            .values()
            .map(|node| semantic_node(asset, document, node))
            .collect();
        snapshot.canonicalize();
        snapshot
    }
}

impl ProjectDomainAdapter for UiProjectAdapter {
    fn domain(&self) -> SemanticName {
        name("cell.ui")
    }

    fn supports(&self, kind: &AssetKind) -> bool {
        matches!(kind, AssetKind::Custom(value) if value == "ui")
    }

    fn create_document(&self, _asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        self.encode(&EditorDocument::empty("UI Document"))
    }

    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if request
            .expected_revision
            .is_some_and(|value| value != revision)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                format!(
                    "expected UI revision {:?}, current revision {revision}",
                    request.expected_revision
                ),
            ));
        }
        if request.dry_run {
            return Err(invalid(
                "semantic dry-run must use ProjectCommandRequest.dry_run",
            ));
        }
        let mut document = self.decode(bytes)?;
        let before = self.snapshot(asset, revision, &document);
        apply_request(&mut document, request)?;
        validate_hierarchy(&document)?;
        let after = self.snapshot(asset, revision + 1, &document);
        Ok(ProjectDomainApplyResult {
            bytes: self.encode(&document)?,
            diff: snapshot_diff(&before, &after),
            reverse_diff: snapshot_diff(&after, &before),
        })
    }

    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.decode(bytes).map(|_| ())
    }

    fn validate_commit(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        let document = self.decode(bytes)?;
        eui::UiDocument::parse(&document.to_xml()).map_err(adapter_error)?;
        eui::StyleSheet::parse(&document.stylesheet).map_err(adapter_error)?;
        Ok(())
    }
}

fn apply_request(
    document: &mut EditorDocument,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    match request.operation.as_str() {
        "ui.widget_create" => {
            let parent = target_widget(request)?;
            let kind = parse_kind(argument_text(request, "ui.widget_kind")?)?;
            let id = document.add_node(parent, kind).map_err(invalid)?;
            if let Some(SemanticValue::Text(name)) = request.arguments.get(&name("ui.name")) {
                document.node_mut(id).expect("new widget exists").name = name.clone();
            }
        }
        "ui.widget_delete" => {
            let target = target_widget(request)?;
            if !document.remove_node(target) {
                return Err(invalid("root or missing widget cannot be deleted"));
            }
        }
        "ui.widget_reparent" => {
            let target = target_widget(request)?;
            let parent = reference_widget(argument_reference(request, "ui.parent")?)?;
            let index = argument_integer(request, "ui.index")?.max(0) as usize;
            if !document.reparent(target, parent, index) {
                return Err(invalid("UI reparent operation is invalid"));
            }
        }
        "ui.widget_reorder" => {
            let target = target_widget(request)?;
            let parent = document
                .parent_of(target)
                .ok_or_else(|| invalid("root widget cannot be reordered"))?;
            let current = document.nodes[&parent]
                .children
                .iter()
                .position(|child| *child == target)
                .expect("parent contains target");
            let target_index = argument_integer(request, "ui.index")?.max(0) as usize;
            let direction = target_index as isize - current as isize;
            if direction != 0 && !document.move_sibling(target, direction) {
                return Err(invalid("UI reorder operation is invalid"));
            }
        }
        "ui.property_set" => {
            let target = target_widget(request)?;
            let property = argument_text(request, "ui.property_name")?;
            let value = argument(request, "ui.property_value")?;
            let node = document
                .node_mut(target)
                .ok_or_else(|| invalid("UI widget does not exist"))?;
            set_property(node, property, value)?;
        }
        "ui.binding_set" => {
            let target = target_widget(request)?;
            let property = argument_text(request, "ui.binding_property")?;
            let path = argument_text(request, "ui.binding_path")?;
            let node = document
                .node_mut(target)
                .ok_or_else(|| invalid("UI widget does not exist"))?;
            node.attributes.insert("bind".into(), path.into());
            node.attributes
                .insert("bind-property".into(), property.into());
        }
        operation => return Err(invalid(format!("unsupported UI operation {operation}"))),
    }
    Ok(())
}

fn set_property(
    node: &mut UiNode,
    property: &str,
    value: &SemanticValue,
) -> Result<(), ProjectCommandError> {
    match property {
        "name" => node.name = text(value)?.into(),
        "text" => node.text = text(value)?.into(),
        "visible" => node.visible = boolean(value)?,
        "x" => node.position.x = number(value)? as f32,
        "y" => node.position.y = number(value)? as f32,
        "width" => node.size.x = number(value)? as f32,
        "height" => node.size.y = number(value)? as f32,
        property if property.starts_with("attribute.") => {
            node.attributes.insert(
                property.trim_start_matches("attribute.").into(),
                text(value)?.into(),
            );
        }
        _ => return Err(invalid(format!("unsupported UI property {property}"))),
    }
    Ok(())
}

fn semantic_node(asset: AssetId, document: &EditorDocument, node: &UiNode) -> SemanticNode {
    let reference = widget_ref(asset, node.id);
    let relations = document.parent_of(node.id).map_or_else(Vec::new, |parent| {
        vec![SemanticRelation {
            kind: name("semantic.contained_by"),
            source: reference.clone(),
            target: widget_ref(asset, parent),
            label: None,
        }]
    });
    let mut properties = BTreeMap::from([
        property("ui.name", SemanticValue::Text(node.name.clone())),
        property("ui.text", SemanticValue::Text(node.text.clone())),
        property("ui.visible", SemanticValue::Bool(node.visible)),
        property("ui.x", SemanticValue::Number(f64::from(node.position.x))),
        property("ui.y", SemanticValue::Number(f64::from(node.position.y))),
        property("ui.width", SemanticValue::Number(f64::from(node.size.x))),
        property("ui.height", SemanticValue::Number(f64::from(node.size.y))),
    ]);
    for (key, value) in &node.attributes {
        properties.insert(
            name(&format!("ui.attribute_{}", normalize_name(key))),
            SemanticProperty {
                value: SemanticValue::Text(value.clone()),
                mutable: true,
                sensitive: false,
            },
        );
    }
    SemanticNode {
        reference,
        kind: name(&format!("ui.widget.{}", kind_name(node.kind))),
        label: node.name.clone(),
        description: Some(node.kind.tag().into()),
        state: SemanticState {
            enabled: node.visible,
            ..SemanticState::default()
        },
        properties,
        relations,
        affordances: Vec::new(),
        origin: Some(SemanticOrigin {
            source_kind: name("ui.editor_widget"),
            document: Some(asset.into_raw()),
            path: Some(format!("ui/widget/{}", node.id.0)),
            span: None,
        }),
    }
}

fn snapshot_diff(before: &SemanticSnapshot, after: &SemanticSnapshot) -> SemanticDiff {
    let before_nodes = before
        .nodes
        .iter()
        .map(|node| (node.reference.clone(), node))
        .collect::<BTreeMap<_, _>>();
    let after_nodes = after
        .nodes
        .iter()
        .map(|node| (node.reference.clone(), node))
        .collect::<BTreeMap<_, _>>();
    let mut changes = Vec::new();
    for (reference, node) in &after_nodes {
        let Some(old) = before_nodes.get(reference) else {
            changes.push(SemanticChange::NodeAdded {
                node: Box::new((*node).clone()),
            });
            continue;
        };
        let property_names = old
            .properties
            .keys()
            .chain(node.properties.keys())
            .cloned()
            .collect::<BTreeSet<_>>();
        for property in property_names {
            let before = old
                .properties
                .get(&property)
                .map(|value| value.value.clone());
            let after = node
                .properties
                .get(&property)
                .map(|value| value.value.clone());
            if before != after {
                changes.push(SemanticChange::PropertyChanged {
                    target: reference.clone(),
                    property,
                    before,
                    after,
                });
            }
        }
        for relation in &node.relations {
            if !old.relations.contains(relation) {
                changes.push(SemanticChange::RelationAdded {
                    relation: relation.clone(),
                });
            }
        }
        for relation in &old.relations {
            if !node.relations.contains(relation) {
                changes.push(SemanticChange::RelationRemoved {
                    relation: relation.clone(),
                });
            }
        }
    }
    for reference in before_nodes.keys() {
        if !after_nodes.contains_key(reference) {
            changes.push(SemanticChange::NodeRemoved {
                target: reference.clone(),
            });
        }
    }
    SemanticDiff { changes }
}

fn validate_hierarchy(document: &EditorDocument) -> Result<(), ProjectCommandError> {
    let mut seen = BTreeSet::new();
    let mut stack = vec![document.root];
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            return Err(adapter_failure(
                "UI hierarchy contains a cycle or duplicate child",
            ));
        }
        let node = document
            .node(id)
            .ok_or_else(|| adapter_failure(format!("UI hierarchy is missing node {id}")))?;
        stack.extend(node.children.iter().copied());
    }
    if seen.len() != document.nodes.len() {
        return Err(adapter_failure("UI document contains unreachable nodes"));
    }
    Ok(())
}

fn target_widget(request: &SemanticActionRequest) -> Result<NodeId, ProjectCommandError> {
    reference_widget(&request.target)
}

fn reference_widget(reference: &SemanticRef) -> Result<NodeId, ProjectCommandError> {
    let SemanticIdentity::DocumentPath { path, .. } = &reference.identity else {
        return Err(invalid("UI target must use a document path"));
    };
    path.as_str()
        .strip_prefix("ui/widget/")
        .ok_or_else(|| invalid("target is not a UI widget"))?
        .parse::<u64>()
        .map(NodeId)
        .map_err(|_| invalid("invalid UI widget ID"))
}

fn widget_ref(asset: AssetId, id: NodeId) -> SemanticRef {
    SemanticRef::document_path(
        name("ui.widget"),
        asset.into_raw(),
        SemanticPath::new(format!("ui/widget/{}", id.0)).expect("UI widget path is valid"),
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

fn number(value: &SemanticValue) -> Result<f64, ProjectCommandError> {
    match value {
        SemanticValue::Number(value) => Ok(*value),
        SemanticValue::Integer(value) => Ok(*value as f64),
        _ => Err(invalid("value must be numeric")),
    }
}

fn parse_kind(value: &str) -> Result<WidgetKind, ProjectCommandError> {
    match value {
        "canvas" => Ok(WidgetKind::Canvas),
        "panel" => Ok(WidgetKind::Panel),
        "vbox" => Ok(WidgetKind::VBox),
        "hbox" => Ok(WidgetKind::HBox),
        "label" => Ok(WidgetKind::Label),
        "button" => Ok(WidgetKind::Button),
        "text_input" => Ok(WidgetKind::TextInput),
        "slider" => Ok(WidgetKind::Slider),
        _ => Err(invalid(format!("unknown UI widget kind {value}"))),
    }
}

fn kind_name(kind: WidgetKind) -> &'static str {
    match kind {
        WidgetKind::Canvas => "canvas",
        WidgetKind::Panel => "panel",
        WidgetKind::VBox => "vbox",
        WidgetKind::HBox => "hbox",
        WidgetKind::Label => "label",
        WidgetKind::Button => "button",
        WidgetKind::TextInput => "text_input",
        WidgetKind::Slider => "slider",
    }
}

fn normalize_name(value: &str) -> String {
    value
        .chars()
        .map(|value| {
            if value.is_ascii_alphanumeric() || value == '_' {
                value.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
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

#[derive(Serialize, Deserialize)]
struct StoredUiDocument {
    schema_version: u32,
    title: String,
    root: u64,
    stylesheet: String,
    nodes: Vec<StoredUiNode>,
}

#[derive(Serialize, Deserialize)]
struct StoredUiNode {
    id: u64,
    kind: WidgetKind,
    name: String,
    text: String,
    position: [f32; 2],
    size: [f32; 2],
    visible: bool,
    children: Vec<u64>,
    attributes: BTreeMap<String, String>,
}
