use std::collections::BTreeMap;

use cell_id::CellId;
use cell_semantics::{
    ActionRisk, ActionStatus, SemanticActionDescriptor, SemanticActionRequest,
    SemanticActionResult, SemanticDiagnostic, SemanticDiff, SemanticName, SemanticNode,
    SemanticOrigin, SemanticParameter, SemanticProperty, SemanticProvider, SemanticProviderError,
    SemanticQuery, SemanticRef, SemanticRelation, SemanticSeverity, SemanticSnapshot,
    SemanticState, SemanticValue, SemanticValueKind, SemanticValueSchema,
};

use crate::{
    BlueprintDefinition, BlueprintEditor, BlueprintNode, NodeCategory, NodeData, NodeId,
    NodeProperty, NodeTemplate, PinDirection, PinType,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NodeIntent {
    Trigger,
    Decide,
    Provide,
    Transform,
    Wait,
    Communicate,
}

impl NodeIntent {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Trigger => "当……发生",
            Self::Decide => "判断",
            Self::Provide => "获取或提供",
            Self::Transform => "计算或转换",
            Self::Wait => "等待",
            Self::Communicate => "显示或通知",
        }
    }

    fn semantic_name(self) -> SemanticName {
        semantic_name(match self {
            Self::Trigger => "blueprint.intent.trigger",
            Self::Decide => "blueprint.intent.decide",
            Self::Provide => "blueprint.intent.provide",
            Self::Transform => "blueprint.intent.transform",
            Self::Wait => "blueprint.intent.wait",
            Self::Communicate => "blueprint.intent.communicate",
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlueprintPortDefinition {
    pub key: String,
    pub label: String,
    pub data_type: PinType,
    pub direction: PinDirection,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlueprintNodeDefinition {
    pub template: NodeTemplate,
    pub kind: SemanticName,
    pub intent: NodeIntent,
    pub category: NodeCategory,
    pub label: String,
    pub description: String,
    pub aliases: Vec<String>,
    pub ports: Vec<BlueprintPortDefinition>,
}

/// Deterministic semantic catalog for every Blueprint node currently exposed
/// by the visual editor.
#[derive(Clone, Debug)]
pub struct BlueprintNodeRegistry {
    definitions: Vec<BlueprintNodeDefinition>,
}

pub struct BlueprintEditSession {
    document: CellId,
    graph: crate::GraphTarget,
    revision: u64,
    editor: BlueprintEditor,
    registry: BlueprintNodeRegistry,
}

impl BlueprintEditSession {
    pub fn new_for_graph(
        document: CellId,
        graph: crate::GraphTarget,
        revision: u64,
        editor: BlueprintEditor,
    ) -> Self {
        Self {
            document,
            graph,
            revision,
            editor,
            registry: BlueprintNodeRegistry::new(),
        }
    }

    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub fn editor(&self) -> &BlueprintEditor {
        &self.editor
    }

    pub fn into_editor(self) -> BlueprintEditor {
        self.editor
    }

    fn adapter(&self) -> BlueprintSemanticAdapter<'_> {
        BlueprintSemanticAdapter::new_for_graph(
            self.document,
            self.graph,
            self.revision,
            &self.editor,
            &self.registry,
        )
    }
}

impl BlueprintEditSession {
    /// Pure caller-supplied identity data; publishing still requires Project Command.
    pub fn apply_action_with_context(
        &mut self,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
    ) -> Result<SemanticActionResult, SemanticProviderError> {
        self.apply_with_context(request, Some(context))
    }
    fn apply_with_context(
        &mut self,
        request: &SemanticActionRequest,
        context: Option<&cell_project::ProjectDomainPrepareContext>,
    ) -> Result<SemanticActionResult, SemanticProviderError> {
        let validation = self.validate_action(request)?;
        if validation.status != ActionStatus::Validated || request.dry_run {
            return Ok(validation);
        }
        let next_revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| SemanticProviderError::Provider("revision overflow".into()))?;
        let before = self.adapter().complete_snapshot();
        if let Some(context) = context {
            crate::project_adapter::apply_semantic_request_for_graph_with_context(
                &mut self.editor,
                &self.registry,
                self.document,
                self.graph,
                request,
                context,
            )
        } else {
            crate::project_adapter::apply_semantic_request_for_graph(
                &mut self.editor,
                &self.registry,
                self.document,
                self.graph,
                request,
            )
        }
        .map_err(|error| SemanticProviderError::Provider(error.to_string()))?;
        self.revision = next_revision;
        let after = self.adapter().complete_snapshot();
        Ok(SemanticActionResult {
            request_id: request.request_id,
            status: ActionStatus::Applied,
            revision: Some(self.revision),
            diff: cell_semantics::diff_complete_snapshots(&before, &after)?,
            diagnostics: Vec::new(),
        })
    }
}

impl SemanticProvider for BlueprintEditSession {
    fn domain(&self) -> SemanticName {
        self.adapter().domain()
    }

    fn snapshot(&self, query: &SemanticQuery) -> Result<SemanticSnapshot, SemanticProviderError> {
        self.adapter().snapshot(query)
    }

    fn validate_action(
        &self,
        request: &SemanticActionRequest,
    ) -> Result<SemanticActionResult, SemanticProviderError> {
        self.adapter().validate_action(request)
    }

    fn apply_action(
        &mut self,
        request: &SemanticActionRequest,
    ) -> Result<SemanticActionResult, SemanticProviderError> {
        self.apply_with_context(request, None)
    }
}

impl Default for BlueprintNodeRegistry {
    fn default() -> Self {
        let definitions = NodeTemplate::ALL.into_iter().map(node_definition).collect();
        Self { definitions }
    }
}

impl BlueprintNodeRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    pub(crate) fn prepare_environment(
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<
        (
            std::sync::Arc<Self>,
            crate::node_definition_source::NodeRegistryMetrics,
        ),
        cell_project::ProjectCommandError,
    > {
        let (definitions, metrics) = crate::node_definition_source::prepare_registry(budget)?;
        let arc = std::mem::size_of::<Self>() as u64 + 2 * std::mem::size_of::<usize>() as u64 + 64;
        budget.reserve(arc, arc, arc)?;
        Ok((std::sync::Arc::new(Self { definitions }), metrics))
    }

    pub fn definitions(&self) -> &[BlueprintNodeDefinition] {
        &self.definitions
    }

    pub fn definition(&self, template: NodeTemplate) -> &BlueprintNodeDefinition {
        self.definitions
            .iter()
            .find(|definition| definition.template == template)
            .expect("every NodeTemplate must have one semantic definition")
    }

    pub fn find_kind(&self, kind: &SemanticName) -> Option<&BlueprintNodeDefinition> {
        self.definitions
            .iter()
            .find(|definition| &definition.kind == kind)
    }
}

fn node_definition(template: NodeTemplate) -> BlueprintNodeDefinition {
    crate::node_definition_source::definition_source(template).materialize()
}

/// Read-only semantic projection of the current visual Blueprint graph.
///
/// Mutating action descriptors are deliberately discoverable, but
/// `apply_action` stays disabled until editor revisions and document
/// transactions own the commit boundary.
pub struct BlueprintSemanticAdapter<'a> {
    document: CellId,
    graph: crate::GraphTarget,
    revision: u64,
    editor: &'a BlueprintEditor,
    registry: &'a BlueprintNodeRegistry,
}

impl<'a> BlueprintSemanticAdapter<'a> {
    /// Canonical read-only value projection used by complete semantic diffs.
    /// This maps a typed property only; it grants no author lease or edit authority.
    pub fn property_semantic_value(property: &NodeProperty) -> SemanticValue {
        node_property_value(property)
    }

    pub fn new_for_graph(
        document: CellId,
        graph: crate::GraphTarget,
        revision: u64,
        editor: &'a BlueprintEditor,
        registry: &'a BlueprintNodeRegistry,
    ) -> Self {
        Self {
            document,
            graph,
            revision,
            editor,
            registry,
        }
    }

    pub fn graph_ref(&self) -> SemanticRef {
        crate::graph_semantic_ref(self.document, self.graph)
    }

    fn all_nodes(&self) -> Vec<SemanticNode> {
        let graph_ref = self.graph_ref();
        let mut nodes = vec![self.graph_node(graph_ref.clone())];
        for node in &self.editor.nodes {
            let node_ref = crate::node_semantic_ref(self.document, self.graph, node.id);
            nodes.push(self.node_snapshot(node, graph_ref.clone(), node_ref.clone()));
            for (index, port) in node.pins().into_iter().enumerate() {
                nodes.push(self.port_snapshot(node, index, port, node_ref.clone()));
            }
        }
        nodes
    }

    /// Internal transaction projection: never route authoritative diffs through query pagination.
    pub(crate) fn complete_snapshot(&self) -> SemanticSnapshot {
        let mut snapshot = SemanticSnapshot::new(self.domain(), self.revision);
        snapshot.nodes = self.all_nodes();
        snapshot.canonicalize();
        snapshot
    }

    /// The complete semantic footprint of one node when its pin inventory and
    /// graph connections are unchanged. This is enough for ordinary property
    /// edits; structural Format Text edits still use the full graph snapshot.
    pub(crate) fn node_family_snapshot(&self, id: NodeId) -> Option<SemanticSnapshot> {
        let node = self.editor.node(id)?;
        let reference = crate::node_semantic_ref(self.document, self.graph, id);
        let mut snapshot = SemanticSnapshot::new(self.domain(), self.revision);
        snapshot
            .nodes
            .push(self.node_snapshot(node, self.graph_ref(), reference.clone()));
        for (index, port) in node.pins().into_iter().enumerate() {
            snapshot
                .nodes
                .push(self.port_snapshot(node, index, port, reference.clone()));
        }
        snapshot.canonicalize();
        Some(snapshot)
    }

    /// Same author RowSource for full, local and creation projections. Geometry
    /// comes from the current visual image; no cached row can retain old values.
    fn author_row_for_visual(
        &self,
        definition: &BlueprintDefinition,
        author: &NodeData,
        node: &BlueprintNode,
    ) -> SemanticNode {
        let actions = crate::action_schema_source::current_source(
            crate::action_schema_source::ActionSchemaFlavor::Behavior,
        );
        crate::node_row_source::utility_node_row(&crate::node_row_source::NodeRowSource {
            document: self.document,
            graph: self.graph,
            node: crate::node_row_source::NodeRecordView::from_author(author),
            geometry: [node.position.x, node.position.y, node.size.x, node.size.y],
            selected: false,
            registry: self.registry.definition(author.template),
            definition: Some(definition),
            signature_lookup: None,
            actions: &actions,
            overrides: crate::node_row_source::RowOverrides::default(),
            record_compact_upper: 0,
        })
    }
    pub(crate) fn author_node_row(
        &self,
        definition: &BlueprintDefinition,
        author: &NodeData,
    ) -> Option<SemanticNode> {
        let visual = self.editor.node(author.id)?;
        Some(self.author_row_for_visual(definition, author, visual))
    }
    pub(crate) fn author_node_family_snapshot(
        &self,
        definition: &BlueprintDefinition,
        author: &NodeData,
    ) -> Option<SemanticSnapshot> {
        let visual = self.editor.node(author.id)?;
        let reference = crate::node_semantic_ref(self.document, self.graph, author.id);
        let mut snapshot = SemanticSnapshot::new(self.domain(), self.revision);
        snapshot
            .nodes
            .push(self.author_row_for_visual(definition, author, visual));
        for (index, port) in visual.pins().into_iter().enumerate() {
            let mut row = self.port_snapshot(visual, index, port, reference.clone());
            crate::behavior::normalize_graph_node(&mut row);
            snapshot.nodes.push(row);
        }
        snapshot.canonicalize();
        Some(snapshot)
    }
    /// The full graph constructor pairs the already validated author/visual
    /// order once, rather than searching all author nodes for each row.
    pub(crate) fn complete_author_snapshot(
        &self,
        definition: &BlueprintDefinition,
        authors: &[NodeData],
    ) -> Option<SemanticSnapshot> {
        self.complete_author_snapshot_with_order(definition, authors, false)
    }
    pub(crate) fn complete_author_snapshot_with_order(
        &self,
        definition: &BlueprintDefinition,
        authors: &[NodeData],
        defer_nodes: bool,
    ) -> Option<SemanticSnapshot> {
        if authors.len() != self.editor.nodes.len() {
            return None;
        }
        let mut snapshot = SemanticSnapshot::new(self.domain(), self.revision);
        let mut graph = self.graph_node(self.graph_ref());
        crate::behavior::normalize_graph_node(&mut graph);
        snapshot.nodes.push(graph);
        for (author, visual) in authors.iter().zip(&self.editor.nodes) {
            if author.id != visual.id {
                return None;
            }
            snapshot
                .nodes
                .push(self.author_row_for_visual(definition, author, visual));
            let node_ref = crate::node_semantic_ref(self.document, self.graph, author.id);
            for (index, port) in visual.pins().into_iter().enumerate() {
                let mut row = self.port_snapshot(visual, index, port, node_ref.clone());
                crate::behavior::normalize_graph_node(&mut row);
                snapshot.nodes.push(row);
            }
        }
        if defer_nodes {
            snapshot.canonicalize_metadata();
        } else {
            snapshot.canonicalize();
        }
        Some(snapshot)
    }

    fn graph_node(&self, reference: SemanticRef) -> SemanticNode {
        SemanticNode {
            reference,
            kind: semantic_name("blueprint.graph.main"),
            label: "主蓝图".into(),
            description: Some("当前可视图的语义快照".into()),
            state: SemanticState {
                enabled: true,
                ..SemanticState::default()
            },
            properties: BTreeMap::from([
                property(
                    "blueprint.node_count",
                    self.editor.nodes.len() as i64,
                    false,
                ),
                property(
                    "blueprint.connection_count",
                    self.editor.connections.len() as i64,
                    false,
                ),
            ]),
            relations: Vec::new(),
            affordances: vec![
                organization_action(),
                extract_function_action(),
                create_node_action(),
                move_nodes_action(),
                delete_nodes_action(),
                duplicate_nodes_action(),
                paste_fragment_action(),
            ],
            origin: Some(SemanticOrigin {
                source_kind: semantic_name("editor.blueprint_graph"),
                document: Some(self.document),
                path: Some(self.graph.graph_path()),
                span: None,
            }),
        }
    }

    // Pure raw projection uses
    // the raw action descriptors; formal author paths supply the current normalized
    // ActionSchemaSource and definition to the same NodeRowSource kernel instead.
    fn node_snapshot(
        &self,
        node: &BlueprintNode,
        _graph_ref: SemanticRef,
        _reference: SemanticRef,
    ) -> SemanticNode {
        use crate::action_schema_source::{
            ActionSchemaFlavor, ActionSchemaSource, OperationSource, SchemaSourceIdentity,
        };
        let operation_names = [
            "blueprint.node_explain",
            "blueprint.node_move",
            "blueprint.node_clone",
            "blueprint.property_set",
            "blueprint.node_delete",
            "blueprint.library_call_rebind",
            "blueprint.library_error_mode",
        ];
        let operations = operation_names.map(|operation| OperationSource {
            target_kinds: &[],
            action: crate::action_schema_source::raw_action_source(operation)
                .expect("declared raw node action"),
        });
        let segments: &[&[OperationSource<'_>]] = &[&operations];
        let actions = ActionSchemaSource {
            flavor: ActionSchemaFlavor::Custom,
            identity: SchemaSourceIdentity {
                namespace: "cell.blueprint.actions.raw-node-row",
                generation: 1,
                schema: cell_semantics::SEMANTIC_SCHEMA_VERSION,
                rules: 1,
            },
            domain: "cell.blueprint",
            segments,
        };
        crate::node_row_source::utility_node_row(&crate::node_row_source::NodeRowSource {
            document: self.document,
            graph: self.graph,
            node: crate::node_row_source::NodeRecordView::from_visual(node),
            geometry: [node.position.x, node.position.y, node.size.x, node.size.y],
            selected: self.editor.selected_node == Some(node.id),
            registry: self.registry.definition(node.template),
            definition: None,
            signature_lookup: None,
            actions: &actions,
            overrides: crate::node_row_source::RowOverrides::default(),
            // Utility getter emits directly. Formal measured paths pass the exact
            // accepted record compact bound and retain the measured borrowed view.
            record_compact_upper: 0,
        })
    }

    fn port_snapshot(
        &self,
        node: &BlueprintNode,
        index: usize,
        port: crate::PinDefinition,
        parent: SemanticRef,
    ) -> SemanticNode {
        use crate::pin_row_source::{
            PinConnections, PinRowSource, materialize_pin_row, measure_pin_row,
        };
        assert_eq!(
            parent,
            crate::node_semantic_ref(self.document, self.graph, node.id)
        );
        let schema = crate::schema_environment::raw_pin_schema();
        let source = PinRowSource {
            document: self.document,
            graph: self.graph,
            node: node.id,
            pin: node.pin_id(index).expect("validated persistent Pin"),
            enabled: node.enabled,
            port: &port,
            connections: PinConnections::Editor {
                editor: self.editor,
                node: node.id,
                index,
            },
            schema,
        };
        let measured = measure_pin_row(&source, |_| Ok::<_, ()>(())).expect("valid Pin row source");
        materialize_pin_row(measured, |_| Ok::<_, ()>(())).expect("valid Pin row projection")
    }

    fn target_exists(&self, target: &SemanticRef) -> bool {
        self.all_nodes()
            .iter()
            .any(|node| &node.reference == target)
    }

    fn target_affordances(&self, target: &SemanticRef) -> Vec<SemanticActionDescriptor> {
        self.all_nodes()
            .into_iter()
            .find(|node| &node.reference == target)
            .map(|node| node.affordances)
            .unwrap_or_default()
    }

    fn result(
        &self,
        request: &SemanticActionRequest,
        status: ActionStatus,
        diagnostics: Vec<SemanticDiagnostic>,
    ) -> SemanticActionResult {
        SemanticActionResult {
            request_id: request.request_id,
            status,
            revision: Some(self.revision),
            diff: SemanticDiff::default(),
            diagnostics,
        }
    }
}

/// Canonical complete outgoing Pin relation for the full graph snapshot.
/// The caller supplies current persistent Pin
/// identities; this helper does not resolve or authorize an external reference.
pub(crate) fn connected_pin_relation(
    document: CellId,
    graph: crate::GraphTarget,
    source: &SemanticRef,
    target_node: NodeId,
    target_pin: crate::BlueprintPinId,
) -> SemanticRelation {
    SemanticRelation {
        kind: semantic_name("blueprint.connected_to"),
        source: source.clone(),
        target: crate::pin_semantic_ref(document, graph, target_node, target_pin),
        label: None,
    }
}

impl SemanticProvider for BlueprintSemanticAdapter<'_> {
    fn domain(&self) -> SemanticName {
        semantic_name("cell.blueprint")
    }

    fn snapshot(&self, query: &SemanticQuery) -> Result<SemanticSnapshot, SemanticProviderError> {
        let mut nodes = self.all_nodes();
        if !query.kinds.is_empty() {
            nodes.retain(|node| query.kinds.contains(&node.kind));
        }
        if let Some(scope) = &query.scope {
            if !self.target_exists(scope) {
                return Err(SemanticProviderError::TargetNotFound(scope.to_string()));
            }
            if !query.include_descendants {
                nodes.retain(|node| &node.reference == scope);
            } else if let Some(prefix) = reference_path(scope) {
                nodes.retain(|node| {
                    reference_path(&node.reference).is_some_and(|path| {
                        path == prefix || path.starts_with(&format!("{prefix}/"))
                    })
                });
            }
        }
        nodes.sort_by(|left, right| left.reference.cmp(&right.reference));
        let offset = query
            .cursor
            .as_deref()
            .unwrap_or("0")
            .parse::<usize>()
            .map_err(|_| SemanticProviderError::InvalidQuery("cursor must be an integer".into()))?;
        let limit = query.limit.unwrap_or(256).clamp(1, 4096) as usize;
        if offset > nodes.len() {
            return Err(SemanticProviderError::InvalidQuery(
                "cursor exceeds the available node count".into(),
            ));
        }
        let end = (offset + limit).min(nodes.len());
        let next_cursor = (end < nodes.len()).then(|| end.to_string());
        let mut snapshot = SemanticSnapshot::new(self.domain(), self.revision);
        snapshot.scope.clone_from(&query.scope);
        snapshot.nodes = nodes[offset..end].to_vec();
        snapshot.next_cursor = next_cursor;
        snapshot.canonicalize();
        Ok(snapshot)
    }

    fn validate_action(
        &self,
        request: &SemanticActionRequest,
    ) -> Result<SemanticActionResult, SemanticProviderError> {
        if request
            .expected_revision
            .is_some_and(|revision| revision != self.revision)
        {
            return Ok(self.result(
                request,
                ActionStatus::Conflict,
                vec![diagnostic(
                    "semantic.revision_conflict",
                    "请求基于旧版本，请重新读取语义快照",
                    vec![request.target.clone()],
                )],
            ));
        }
        if !self.target_exists(&request.target) {
            return Err(SemanticProviderError::TargetNotFound(
                request.target.to_string(),
            ));
        }
        let descriptor = self
            .target_affordances(&request.target)
            .into_iter()
            .find(|action| action.operation == request.operation);
        let Some(descriptor) = descriptor else {
            return Ok(self.result(
                request,
                ActionStatus::Rejected,
                vec![diagnostic(
                    "semantic.action_not_available",
                    "目标在当前状态下不提供该操作",
                    vec![request.target.clone()],
                )],
            ));
        };
        if let Some(message) = validate_arguments(&descriptor, &request.arguments) {
            return Ok(self.result(
                request,
                ActionStatus::Rejected,
                vec![diagnostic(
                    "semantic.invalid_arguments",
                    &message,
                    vec![request.target.clone()],
                )],
            ));
        }
        Ok(self.result(request, ActionStatus::Validated, Vec::new()))
    }

    fn apply_action(
        &mut self,
        request: &SemanticActionRequest,
    ) -> Result<SemanticActionResult, SemanticProviderError> {
        let validation = self.validate_action(request)?;
        if validation.status != ActionStatus::Validated {
            return Ok(validation);
        }
        if request.dry_run {
            return Ok(validation);
        }
        Ok(self.result(
            request,
            ActionStatus::Unsupported,
            vec![diagnostic(
                "semantic.prototype_read_only",
                "Blueprint 语义原型尚未接入文档 Revision 和事务，因此不会修改图",
                vec![request.target.clone()],
            )],
        ))
    }
}

fn property(
    name: &str,
    value: impl IntoSemanticValue,
    mutable: bool,
) -> (SemanticName, SemanticProperty) {
    (
        semantic_name(name),
        SemanticProperty {
            value: value.into_semantic_value(),
            mutable,
            sensitive: false,
        },
    )
}

fn organization_action() -> SemanticActionDescriptor {
    crate::action_schema_source::raw_action_source("blueprint.organize")
        .expect("declared Blueprint action")
        .emit()
        .expect("valid Blueprint action")
}

fn extract_function_action() -> SemanticActionDescriptor {
    crate::action_schema_source::raw_action_source("behavior.function_extract")
        .expect("declared Blueprint action")
        .emit()
        .expect("valid Blueprint action")
}

fn create_node_action() -> SemanticActionDescriptor {
    crate::action_schema_source::raw_action_source("blueprint.node_create")
        .expect("declared Blueprint action")
        .emit()
        .expect("valid Blueprint action")
}

fn explain_node_action() -> SemanticActionDescriptor {
    crate::action_schema_source::raw_action_source("blueprint.node_explain")
        .expect("declared Blueprint action")
        .emit()
        .expect("valid Blueprint action")
}

fn move_node_action() -> SemanticActionDescriptor {
    crate::action_schema_source::raw_action_source("blueprint.node_move")
        .expect("declared Blueprint action")
        .emit()
        .expect("valid Blueprint action")
}

fn clone_node_action() -> SemanticActionDescriptor {
    crate::action_schema_source::raw_action_source("blueprint.node_clone")
        .expect("declared Blueprint action")
        .emit()
        .expect("valid Blueprint action")
}

fn create_library_call_action() -> SemanticActionDescriptor {
    crate::action_schema_source::raw_action_source("blueprint.library_call_create")
        .expect("declared Blueprint action")
        .emit()
        .expect("valid Blueprint action")
}

fn library_error_mode_action() -> SemanticActionDescriptor {
    crate::action_schema_source::raw_action_source("blueprint.library_error_mode")
        .expect("declared Blueprint action")
        .emit()
        .expect("valid Blueprint action")
}

fn rebind_library_call_action() -> SemanticActionDescriptor {
    crate::action_schema_source::raw_action_source("blueprint.library_call_rebind")
        .expect("declared Blueprint action")
        .emit()
        .expect("valid Blueprint action")
}

fn set_property_action() -> SemanticActionDescriptor {
    crate::action_schema_source::raw_action_source("blueprint.property_set")
        .expect("declared Blueprint action")
        .emit()
        .expect("valid Blueprint action")
}

fn delete_node_action() -> SemanticActionDescriptor {
    crate::action_schema_source::raw_action_source("blueprint.node_delete")
        .expect("declared Blueprint action")
        .emit()
        .expect("valid Blueprint action")
}

fn move_nodes_action() -> SemanticActionDescriptor {
    crate::action_schema_source::raw_action_source("blueprint.nodes_move")
        .expect("declared Blueprint action")
        .emit()
        .expect("valid Blueprint action")
}

fn delete_nodes_action() -> SemanticActionDescriptor {
    crate::action_schema_source::raw_action_source("blueprint.nodes_delete")
        .expect("declared Blueprint action")
        .emit()
        .expect("valid Blueprint action")
}

fn duplicate_nodes_action() -> SemanticActionDescriptor {
    crate::action_schema_source::raw_action_source("blueprint.nodes_duplicate")
        .expect("declared Blueprint action")
        .emit()
        .expect("valid Blueprint action")
}

fn paste_fragment_action() -> SemanticActionDescriptor {
    crate::action_schema_source::raw_action_source("blueprint.fragment_paste")
        .expect("declared Blueprint action")
        .emit()
        .expect("valid Blueprint action")
}

fn disconnect_port_action() -> SemanticActionDescriptor {
    crate::action_schema_source::raw_action_source("blueprint.pin_disconnect")
        .expect("declared Blueprint action")
        .emit()
        .expect("valid Blueprint action")
}

fn connect_port_action() -> SemanticActionDescriptor {
    crate::action_schema_source::raw_action_source("blueprint.pin_connect")
        .expect("declared Blueprint action")
        .emit()
        .expect("valid Blueprint action")
}

fn diagnostic(code: &str, message: &str, related: Vec<SemanticRef>) -> SemanticDiagnostic {
    SemanticDiagnostic {
        code: semantic_name(code),
        severity: SemanticSeverity::Error,
        message: message.into(),
        related,
        suggested_actions: Vec::new(),
        trace_id: None,
    }
}

fn validate_arguments(
    descriptor: &SemanticActionDescriptor,
    arguments: &BTreeMap<SemanticName, SemanticValue>,
) -> Option<String> {
    for parameter in &descriptor.parameters {
        let value = arguments.get(&parameter.name);
        if parameter.schema.required && value.is_none() {
            return Some(format!("缺少必需参数 {}", parameter.name));
        }
        let Some(value) = value else {
            continue;
        };
        if parameter
            .schema
            .kind
            .is_some_and(|expected| expected != value.kind())
        {
            return Some(format!(
                "参数 {} 类型错误，收到 {:?}",
                parameter.name,
                value.kind()
            ));
        }
        if !parameter.schema.allowed.is_empty() && !parameter.schema.allowed.contains(value) {
            return Some(format!("参数 {} 不在允许值集合中", parameter.name));
        }
        let numeric = match value {
            SemanticValue::Integer(value) => Some(*value as f64),
            SemanticValue::Number(value) => Some(*value),
            _ => None,
        };
        if let Some(value) = numeric {
            if parameter
                .schema
                .minimum
                .is_some_and(|minimum| value < minimum)
            {
                return Some(format!("参数 {} 小于最小值", parameter.name));
            }
            if parameter
                .schema
                .maximum
                .is_some_and(|maximum| value > maximum)
            {
                return Some(format!("参数 {} 大于最大值", parameter.name));
            }
        }
    }
    if let Some(name) = arguments.keys().find(|name| {
        !descriptor
            .parameters
            .iter()
            .any(|parameter| &parameter.name == *name)
    }) {
        return Some(format!("未知参数 {name}"));
    }
    None
}

fn reference_path(reference: &SemanticRef) -> Option<&str> {
    match &reference.identity {
        cell_semantics::SemanticIdentity::DocumentPath { path, .. } => Some(path.as_str()),
        _ => None,
    }
}

fn node_property_value(property: &NodeProperty) -> SemanticValue {
    match property {
        NodeProperty::Float(value) | NodeProperty::Duration(value) => SemanticValue::Number(*value),
        NodeProperty::Integer(value) => SemanticValue::Integer(*value),
        NodeProperty::Text(value) | NodeProperty::Object(value) => {
            SemanticValue::Text(value.clone())
        }
        NodeProperty::Boolean(value) => SemanticValue::Bool(*value),
        NodeProperty::Color(value) => SemanticValue::List(
            value
                .iter()
                .map(|component| SemanticValue::Number(f64::from(*component)))
                .collect(),
        ),
        NodeProperty::Vector(value) => {
            SemanticValue::List(value.iter().copied().map(SemanticValue::Number).collect())
        }
        NodeProperty::PrintString(settings) => SemanticValue::Object(BTreeMap::from([
            (
                semantic_name("blueprint.text"),
                SemanticValue::Text(settings.text.clone()),
            ),
            (
                semantic_name("blueprint.print_to_screen"),
                SemanticValue::Bool(settings.print_to_screen),
            ),
            (
                semantic_name("blueprint.print_to_log"),
                SemanticValue::Bool(settings.print_to_log),
            ),
            (
                semantic_name("blueprint.key"),
                SemanticValue::Text(settings.key.clone()),
            ),
            (
                semantic_name("blueprint.text_color"),
                settings.color.legacy_name().map_or_else(
                    || {
                        SemanticValue::List(
                            settings
                                .color
                                .rgba()
                                .into_iter()
                                .map(|value| SemanticValue::Number(f64::from(value)))
                                .collect(),
                        )
                    },
                    |name| SemanticValue::Text(name.into()),
                ),
            ),
            (
                semantic_name("blueprint.duration"),
                SemanticValue::Number(settings.duration),
            ),
        ])),
        NodeProperty::LibraryCall(_)
        | NodeProperty::Collection(_)
        | NodeProperty::Local(_)
        | NodeProperty::Variable(_)
        | NodeProperty::Event(_)
        | NodeProperty::Parameter(_)
        | NodeProperty::Binding(_)
        | NodeProperty::Export(_)
        | NodeProperty::Type(_)
        | NodeProperty::Comparison(_)
        | NodeProperty::HostCall(_)
        | NodeProperty::PublicInterface(_) => {
            SemanticValue::Text(serde_json::to_string(property).expect("pure author property"))
        }
        NodeProperty::None => SemanticValue::Null,
    }
}

fn semantic_name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("built-in Blueprint semantic names are valid")
}

trait IntoSemanticValue {
    fn into_semantic_value(self) -> SemanticValue;
}

impl IntoSemanticValue for bool {
    fn into_semantic_value(self) -> SemanticValue {
        SemanticValue::Bool(self)
    }
}

impl IntoSemanticValue for i64 {
    fn into_semantic_value(self) -> SemanticValue {
        SemanticValue::Integer(self)
    }
}

impl IntoSemanticValue for f64 {
    fn into_semantic_value(self) -> SemanticValue {
        SemanticValue::Number(self)
    }
}

impl IntoSemanticValue for String {
    fn into_semantic_value(self) -> SemanticValue {
        SemanticValue::Text(self)
    }
}

impl IntoSemanticValue for &str {
    fn into_semantic_value(self) -> SemanticValue {
        SemanticValue::Text(self.into())
    }
}

pub(crate) fn project_operation_schema() -> cell_project::ProjectDomainSchema {
    crate::schema_environment::schema(crate::action_schema_source::ActionSchemaFlavor::Project)
        .clone()
}

#[cfg(test)]
mod tests {
    use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
    use cell_semantics::{
        ActionStatus, SemanticActionRequest, SemanticProvider, SemanticQuery, SemanticRequestId,
    };
    use math::Vec2;
    use std::collections::BTreeSet;

    use super::*;

    fn graph_target() -> crate::GraphTarget {
        let ids = cell_id::NamespacedIdGenerator::new(document_id());
        crate::GraphTarget::Definition {
            definition: ids.derive("fixture/definition"),
            graph: ids.derive("fixture/graph"),
        }
    }
    fn document_id() -> CellId {
        SequenceIdGenerator::default().next_raw()
    }

    fn request_id() -> SemanticRequestId {
        let raw = SequenceIdGenerator::new(9).next_raw();
        SemanticRequestId::from_raw(raw)
    }

    #[test]
    fn registry_covers_every_template_with_unique_stable_kinds() {
        let registry = BlueprintNodeRegistry::new();
        let kinds = registry
            .definitions()
            .iter()
            .map(|definition| definition.kind.clone())
            .collect::<BTreeSet<_>>();

        assert_eq!(registry.definitions().len(), NodeTemplate::ALL.len());
        assert_eq!(kinds.len(), NodeTemplate::ALL.len());
        for template in NodeTemplate::ALL {
            let definition = registry.definition(template);
            assert_eq!(definition.label, template.title());
            assert_eq!(definition.description, template.description());
            assert_eq!(definition.ports.len(), template.pins().len());
        }
    }

    #[test]
    fn snapshot_exposes_graph_nodes_pins_connections_and_affordances() {
        let mut editor = BlueprintEditor::new();
        let begin = editor.add_node(NodeTemplate::BeginPlay, Vec2::new(10.0, 20.0));
        let print = editor.add_node(NodeTemplate::PrintString, Vec2::new(300.0, 20.0));
        editor.connect(begin, 0, print, 0).unwrap();
        let registry = BlueprintNodeRegistry::new();
        let adapter = BlueprintSemanticAdapter::new_for_graph(
            document_id(),
            graph_target(),
            12,
            &editor,
            &registry,
        );

        let snapshot = adapter.snapshot(&SemanticQuery::default()).unwrap();

        assert_eq!(snapshot.revision, 12);
        assert_eq!(snapshot.nodes.len(), 1 + 2 + 1 + 8);
        assert!(snapshot.nodes.iter().any(|node| {
            node.kind == semantic_name("blueprint.event.begin_play")
                && node
                    .affordances
                    .iter()
                    .any(|action| action.operation == semantic_name("blueprint.node_move"))
        }));
        assert!(snapshot.nodes.iter().any(|node| {
            node.relations
                .iter()
                .any(|relation| relation.kind == semantic_name("blueprint.connected_to"))
        }));
    }

    #[test]
    fn mutation_is_discoverable_and_validatable_but_read_only_prototype_never_applies() {
        let editor = BlueprintEditor::new();
        let registry = BlueprintNodeRegistry::new();
        let mut adapter = BlueprintSemanticAdapter::new_for_graph(
            document_id(),
            graph_target(),
            4,
            &editor,
            &registry,
        );
        let request = SemanticActionRequest {
            request_id: request_id(),
            target: adapter.graph_ref(),
            operation: semantic_name("blueprint.node_create"),
            arguments: BTreeMap::from([
                (
                    semantic_name("blueprint.node_kind"),
                    SemanticValue::Text("blueprint.flow.branch".into()),
                ),
                (
                    semantic_name("blueprint.position_x"),
                    SemanticValue::Number(100.0),
                ),
                (
                    semantic_name("blueprint.position_y"),
                    SemanticValue::Number(120.0),
                ),
            ]),
            expected_revision: Some(4),
            dry_run: true,
        };

        assert_eq!(
            adapter.validate_action(&request).unwrap().status,
            ActionStatus::Validated
        );
        let apply_request = SemanticActionRequest {
            dry_run: false,
            ..request
        };
        assert_eq!(
            adapter.apply_action(&apply_request).unwrap().status,
            ActionStatus::Unsupported
        );
        assert!(editor.nodes.is_empty());
    }

    #[test]
    fn stale_revision_is_reported_as_conflict() {
        let editor = BlueprintEditor::new();
        let registry = BlueprintNodeRegistry::new();
        let adapter = BlueprintSemanticAdapter::new_for_graph(
            document_id(),
            graph_target(),
            8,
            &editor,
            &registry,
        );
        let request = SemanticActionRequest {
            request_id: request_id(),
            target: adapter.graph_ref(),
            operation: semantic_name("blueprint.node_create"),
            arguments: BTreeMap::new(),
            expected_revision: Some(7),
            dry_run: true,
        };

        let result = adapter.validate_action(&request).unwrap();
        assert_eq!(result.status, ActionStatus::Conflict);
        assert_eq!(
            result.diagnostics[0].code,
            semantic_name("semantic.revision_conflict")
        );
    }

    #[test]
    fn edit_session_applies_revisioned_actions_without_owning_undo_history() {
        let mut session = BlueprintEditSession::new_for_graph(
            document_id(),
            graph_target(),
            0,
            BlueprintEditor::new(),
        );
        let graph = session
            .snapshot(&SemanticQuery::default())
            .unwrap()
            .nodes
            .into_iter()
            .find(|node| node.kind == semantic_name("blueprint.graph.main"))
            .unwrap()
            .reference;
        let request = SemanticActionRequest {
            request_id: request_id(),
            target: graph,
            operation: semantic_name("blueprint.node_create"),
            arguments: BTreeMap::from([
                (
                    semantic_name("blueprint.node_kind"),
                    SemanticValue::Text("blueprint.flow.branch".into()),
                ),
                (
                    semantic_name("blueprint.position_x"),
                    SemanticValue::Number(100.0),
                ),
                (
                    semantic_name("blueprint.position_y"),
                    SemanticValue::Number(120.0),
                ),
            ]),
            expected_revision: Some(0),
            dry_run: false,
        };

        assert!(
            session.apply_action(&request).is_err(),
            "creating identities requires Project preparation context"
        );
        let mut ids = cell_id::SequenceIdGenerator::new(777_333_000);
        let context = cell_project::ProjectDomainPrepareContext::new(
            ids.generate(),
            db::AssetId::from_raw(document_id()),
            ids.generate(),
            cell_project::ProjectEditCursor {
                session: ids.generate(),
                seq: 0,
            },
        );
        let result = session
            .apply_action_with_context(&request, &context)
            .unwrap();

        assert_eq!(result.status, ActionStatus::Applied);
        assert_eq!(result.revision, Some(1));
        assert_eq!(session.revision(), 1);
        assert_eq!(session.editor().nodes.len(), 1);
        assert!(
            result
                .diff
                .changes
                .iter()
                .any(|change| matches!(change, cell_semantics::SemanticChange::NodeAdded { .. }))
        );
    }
}
