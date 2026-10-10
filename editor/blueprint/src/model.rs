use std::collections::HashSet;

use blueprint::{Graph, Node, NodeKind as RuntimeNodeKind, Value};
use math::{Rect, Vec2};

pub use blueprint_definition::{
    BlueprintNodeId, BlueprintPinId, NodeCategory, NodeId, NodeProperty, NodeTemplate,
    PinDefinition, PinDirection, PinType, PrintStringColor, PrintStringProperty,
};
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};

/// Editor geometry extension; canonical template sizes are pure arrays.
pub trait NodeTemplateGeometry {
    fn default_size(self) -> Vec2;
}
impl NodeTemplateGeometry for NodeTemplate {
    fn default_size(self) -> Vec2 {
        let [x, y] = self.default_size_array();
        Vec2::new(x, y)
    }
}

#[derive(Clone, Debug)]
pub struct BlueprintNode {
    pub id: NodeId,
    pub template: NodeTemplate,
    pub title: String,
    pub position: Vec2,
    pub size: Vec2,
    pub enabled: bool,
    pub property: NodeProperty,
    pub format_text_arguments: usize,
    pub(crate) pin_ids: Vec<BlueprintPinId>,
    pub dynamic_pins: Vec<PinDefinition>,
}

impl BlueprintNode {
    pub fn new(id: NodeId, template: NodeTemplate, position: Vec2) -> Self {
        let mut node = Self {
            id,
            template,
            title: template.title().to_string(),
            position,
            size: {
                let [x, y] = template.default_size_array();
                Vec2::new(x, y)
            },
            enabled: true,
            property: NodeProperty::for_template(template),
            format_text_arguments: 1,
            pin_ids: Vec::new(),
            dynamic_pins: Vec::new(),
        };
        node.dynamic_pins = crate::NodeData::new(id, template).dynamic_pins;
        let ids = NamespacedIdGenerator::new(*id.as_raw());
        node.pin_ids = node
            .pins()
            .iter()
            .map(|pin| ids.derive(format!("pin/{}", pin.id)))
            .collect();
        node
    }

    pub fn pin_id(&self, index: usize) -> Option<BlueprintPinId> {
        self.pin_ids.get(index).copied()
    }
    pub fn pin_index(&self, id: BlueprintPinId) -> Option<usize> {
        self.pin_ids.iter().position(|candidate| *candidate == id)
    }

    pub fn rect(&self) -> Rect {
        Rect::from_min_max(self.position, self.position + self.size)
    }

    pub fn pin_count(&self) -> usize {
        if !self.dynamic_pins.is_empty() {
            return self.dynamic_pins.len();
        }
        if self.template == NodeTemplate::FormatText {
            self.format_text_arguments.min(8) + 2
        } else {
            self.template.pins().len()
        }
    }
    pub fn pins(&self) -> Vec<PinDefinition> {
        (0..self.pin_count())
            .filter_map(|index| self.pin(index))
            .cloned()
            .collect()
    }
    pub fn pin(&self, pin_index: usize) -> Option<&PinDefinition> {
        if self.dynamic_pins.is_empty() {
            blueprint_definition::node_pin(self.template, self.format_text_arguments, pin_index)
        } else {
            self.dynamic_pins.get(pin_index)
        }
    }
}

impl From<&BlueprintNode> for crate::NodeData {
    fn from(node: &BlueprintNode) -> Self {
        Self {
            id: node.id,
            template: node.template,
            title: node.title.clone(),
            enabled: node.enabled,
            property: node.property.clone(),
            format_text_arguments: node.format_text_arguments,
            pins: node.pin_ids.clone(),
            dynamic_pins: node.dynamic_pins.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlueprintConnection {
    pub from_node: NodeId,
    pub from_pin: usize,
    pub to_node: NodeId,
    pub to_pin: usize,
    pub data_type: PinType,
}

impl BlueprintConnection {
    /// A new flow wire replaces its source's single continuation; a data wire
    /// replaces its target's single value. Flow inputs may merge continuations.
    pub fn is_replaced_by(&self, new: &Self) -> bool {
        if new.data_type == PinType::Flow {
            self.from_node == new.from_node && self.from_pin == new.from_pin
        } else {
            self.to_node == new.to_node && self.to_pin == new.to_pin
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasView {
    pub origin: Vec2,
    pub zoom: f32,
    pub min_zoom: f32,
    pub max_zoom: f32,
}

impl Default for CanvasView {
    fn default() -> Self {
        Self {
            origin: Vec2::new(-35.0, -20.0),
            zoom: 0.85,
            min_zoom: 0.25,
            max_zoom: 2.5,
        }
    }
}

impl CanvasView {
    pub fn canvas_to_screen(self, point: Vec2, viewport_min: Vec2) -> Vec2 {
        viewport_min + (point - self.origin) * self.zoom
    }

    pub fn screen_to_canvas(self, point: Vec2, viewport_min: Vec2) -> Vec2 {
        self.origin + (point - viewport_min) / self.zoom
    }

    pub fn pan_screen(&mut self, delta: Vec2) {
        if delta.x.is_finite() && delta.y.is_finite() {
            self.origin -= delta / self.zoom.max(0.001);
        }
    }

    pub fn zoom_at(&mut self, screen: Vec2, viewport_min: Vec2, factor: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let anchor = self.screen_to_canvas(screen, viewport_min);
        let next = (self.zoom * factor).clamp(self.min_zoom, self.max_zoom);
        if (next - self.zoom).abs() <= f32::EPSILON {
            return;
        }
        self.zoom = next;
        self.origin = anchor - (screen - viewport_min) / next;
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RunState {
    Idle,
    Running,
    Completed(String),
    Stopped,
    Failed(String),
}

impl RunState {
    pub fn label(&self) -> &str {
        match self {
            Self::Idle => "就绪",
            Self::Running => "运行中",
            Self::Completed(message) | Self::Failed(message) => message,
            Self::Stopped => "已终止",
        }
    }

    pub const fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConnectionError {
    NodeNotFound,
    PinNotFound,
    DirectionMismatch,
    TypeMismatch { from: PinType, to: PinType },
    SameNode,
}

#[derive(Clone, Debug)]
pub struct CompiledBlueprint {
    pub graph: Graph,
    pub entry: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CompileError {
    NoExecutableNode,
    MultipleBeginPlay,
    InvalidProperty(NodeId),
    InvalidConnection(String),
    InvalidControlFlow(String),
}

#[derive(Clone, Debug)]
pub struct BlueprintEditor {
    pub presentation: crate::GraphPresentation,
    pub view: CanvasView,
    pub nodes: Vec<BlueprintNode>,
    pub connections: Vec<BlueprintConnection>,
    pub selected_node: Option<NodeId>,
    pub run_state: RunState,
}

impl Default for BlueprintEditor {
    fn default() -> Self {
        let mut editor = Self::new();
        let event = editor.add_node(NodeTemplate::BeginPlay, Vec2::new(100.0, 150.0));
        let lhs = editor.add_node(NodeTemplate::Float, Vec2::new(80.0, 390.0));
        let rhs = editor.add_node(NodeTemplate::Float, Vec2::new(80.0, 570.0));
        let add = editor.add_node(NodeTemplate::Add, Vec2::new(380.0, 450.0));
        let print = editor.add_node(NodeTemplate::PrintString, Vec2::new(610.0, 230.0));
        editor.node_mut(rhs).unwrap().property = NodeProperty::Float(2.0);

        editor.connect(event, 0, print, 0).unwrap();
        editor.connect(lhs, 0, add, 0).unwrap();
        editor.connect(rhs, 0, add, 1).unwrap();
        editor.connect(add, 2, print, 1).unwrap();
        editor.selected_node = Some(add);
        editor
    }
}

impl BlueprintEditor {
    pub fn new() -> Self {
        Self {
            presentation: crate::GraphPresentation::default(),
            view: CanvasView::default(),
            nodes: Vec::new(),
            connections: Vec::new(),
            selected_node: None,
            run_state: RunState::Idle,
        }
    }

    pub(crate) fn from_document_parts(
        view: CanvasView,
        nodes: Vec<BlueprintNode>,
        connections: Vec<BlueprintConnection>,
    ) -> Self {
        Self {
            presentation: crate::GraphPresentation::default(),
            view,
            nodes,
            connections,
            selected_node: None,
            run_state: RunState::Idle,
        }
    }

    pub fn remove_node(&mut self, id: NodeId) -> Option<BlueprintNode> {
        let index = self.nodes.iter().position(|node| node.id == id)?;
        let node = self.nodes.remove(index);
        self.connections
            .retain(|connection| connection.from_node != id && connection.to_node != id);
        if self.selected_node == Some(id) {
            self.selected_node = None;
        }
        Some(node)
    }

    pub fn add_node(&mut self, template: NodeTemplate, position: Vec2) -> NodeId {
        let id = SystemIdGenerator.generate();
        let node = BlueprintNode::new(id, template, position);
        self.presentation.nodes.insert(
            id,
            crate::NodePresentation::for_node(
                &crate::NodeData::from(&node),
                [position.x, position.y],
            ),
        );
        self.nodes.push(node);
        self.selected_node = Some(id);
        id
    }
    pub fn add_format_text_argument(&mut self, id: NodeId) -> bool {
        let Some(node) = self.node_mut(id) else {
            return false;
        };
        if node.template != NodeTemplate::FormatText || node.format_text_arguments >= 8 {
            return false;
        }
        let output_index = node.format_text_arguments + 1;
        node.pin_ids
            .insert(output_index, SystemIdGenerator.generate());
        node.format_text_arguments += 1;
        node.size.y += 28.0;
        for connection in &mut self.connections {
            if connection.from_node == id && connection.from_pin == output_index {
                connection.from_pin += 1;
            }
        }
        true
    }

    /// Resize Format Text inputs while retaining surviving pin identities and the output pin.
    pub fn set_format_text_arguments(&mut self, id: NodeId, count: usize) -> bool {
        let Some(node) = self.node(id) else {
            return false;
        };
        if node.template != NodeTemplate::FormatText || !(1..=8).contains(&count) {
            return false;
        }
        let old = node.format_text_arguments;
        if count >= old {
            for _ in old..count {
                self.add_format_text_argument(id);
            }
            return true;
        }
        self.connections
            .retain(|edge| !(edge.to_node == id && edge.to_pin > count && edge.to_pin <= old));
        for edge in &mut self.connections {
            if edge.from_node == id && edge.from_pin == old + 1 {
                edge.from_pin = count + 1;
            }
        }
        let node = self.node_mut(id).expect("validated node");
        node.pin_ids.drain(count + 1..old + 1);
        node.format_text_arguments = count;
        node.size.y -= (old - count) as f32 * 28.;
        true
    }

    pub fn node(&self, id: NodeId) -> Option<&BlueprintNode> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut BlueprintNode> {
        self.nodes.iter_mut().find(|node| node.id == id)
    }

    pub fn selected_node(&self) -> Option<&BlueprintNode> {
        self.selected_node.and_then(|id| self.node(id))
    }

    pub fn select_at(&mut self, canvas_position: Vec2) -> Option<NodeId> {
        let selected = self
            .nodes
            .iter()
            .rev()
            .find(|node| {
                let rect = node.rect();
                canvas_position.x >= rect.min.x
                    && canvas_position.x <= rect.max.x
                    && canvas_position.y >= rect.min.y
                    && canvas_position.y <= rect.max.y
            })
            .map(|node| node.id);
        self.selected_node = selected;
        selected
    }

    pub fn move_node(&mut self, id: NodeId, position: Vec2) -> bool {
        let Some(node) = self.node_mut(id) else {
            return false;
        };
        if !position.x.is_finite() || !position.y.is_finite() {
            return false;
        }
        node.position = position;
        true
    }

    pub fn connect(
        &mut self,
        from_node: NodeId,
        from_pin: usize,
        to_node: NodeId,
        to_pin: usize,
    ) -> Result<(), ConnectionError> {
        if from_node == to_node {
            return Err(ConnectionError::SameNode);
        }
        let from = self.node(from_node).ok_or(ConnectionError::NodeNotFound)?;
        let to = self.node(to_node).ok_or(ConnectionError::NodeNotFound)?;
        let from_pin_def = from.pin(from_pin).ok_or(ConnectionError::PinNotFound)?;
        let to_pin_def = to.pin(to_pin).ok_or(ConnectionError::PinNotFound)?;
        if from_pin_def.direction != PinDirection::Output
            || to_pin_def.direction != PinDirection::Input
        {
            return Err(ConnectionError::DirectionMismatch);
        }
        if !to_pin_def.data_type.accepts(from_pin_def.data_type) {
            return Err(ConnectionError::TypeMismatch {
                from: from_pin_def.data_type,
                to: to_pin_def.data_type,
            });
        }

        let data_type = from_pin_def.data_type;
        let new = BlueprintConnection {
            from_node,
            from_pin,
            to_node,
            to_pin,
            data_type,
        };
        self.connections
            .retain(|connection| !connection.is_replaced_by(&new));
        self.connections.push(new);
        Ok(())
    }

    /// Removes every connection attached to one pin, matching Unreal's
    /// Alt+left-click "Break All Connections" action.
    pub fn disconnect_pin(
        &mut self,
        node_id: NodeId,
        pin_index: usize,
    ) -> Result<usize, ConnectionError> {
        let pin = self
            .node(node_id)
            .ok_or(ConnectionError::NodeNotFound)?
            .pin(pin_index)
            .ok_or(ConnectionError::PinNotFound)?;
        let before = self.connections.len();
        match pin.direction {
            PinDirection::Input => self.connections.retain(|connection| {
                connection.to_node != node_id || connection.to_pin != pin_index
            }),
            PinDirection::Output => self.connections.retain(|connection| {
                connection.from_node != node_id || connection.from_pin != pin_index
            }),
        }
        Ok(before - self.connections.len())
    }

    pub fn begin_run(&mut self) {
        self.run_state = RunState::Running;
    }

    pub fn complete_run(&mut self, message: impl Into<String>) {
        self.run_state = RunState::Completed(message.into());
    }

    pub fn fail_run(&mut self, message: impl Into<String>) {
        self.run_state = RunState::Failed(message.into());
    }

    pub fn stop_run(&mut self) {
        self.run_state = RunState::Stopped;
    }

    /// Export stable author data without selection, canvas navigation or run state.
    pub fn to_graph_data(&self) -> Result<crate::GraphData, crate::DefinitionError> {
        let nodes: Vec<crate::NodeData> = self
            .nodes
            .iter()
            .map(|node| crate::NodeData {
                id: node.id,
                template: node.template,
                title: node.title.clone(),
                enabled: node.enabled,
                property: node.property.clone(),
                format_text_arguments: node.format_text_arguments,
                pins: node.pin_ids.clone(),
                dynamic_pins: node.dynamic_pins.clone(),
            })
            .collect();
        let connections = self
            .connections
            .iter()
            .map(|edge| {
                Ok(crate::ConnectionData {
                    from_node: edge.from_node,
                    to_node: edge.to_node,
                    from_pin: self
                        .node(edge.from_node)
                        .and_then(|node| node.pin_id(edge.from_pin))
                        .ok_or(crate::DefinitionError::InvalidConnection)?,
                    to_pin: self
                        .node(edge.to_node)
                        .and_then(|node| node.pin_id(edge.to_pin))
                        .ok_or(crate::DefinitionError::InvalidConnection)?,
                })
            })
            .collect::<Result<Vec<_>, crate::DefinitionError>>()?;
        let mut presentation = self.presentation.clone();
        for (node, logical) in self.nodes.iter().zip(&nodes) {
            let layout = crate::NodePresentation {
                position: [node.position.x, node.position.y],
                size: [node.size.x, node.size.y],
            };
            if presentation.nodes.contains_key(&node.id)
                || layout != crate::NodePresentation::for_node(logical, [0., 0.])
            {
                presentation.nodes.insert(node.id, layout);
            }
        }
        presentation.retain_graph(&nodes, &connections);
        let data = crate::GraphData {
            nodes,
            connections,
            presentation,
        };
        data.validate(crate::DefinitionLimits::default())?;
        Ok(data)
    }
    pub fn from_graph_data(data: &crate::GraphData) -> Result<Self, crate::DefinitionError> {
        data.validate(crate::DefinitionLimits::default())?;
        let nodes = data
            .nodes
            .iter()
            .map(|node| {
                let appearance = data.node_presentation(node);
                BlueprintNode {
                    id: node.id,
                    template: node.template,
                    title: node.title.clone(),
                    position: Vec2::new(appearance.position[0], appearance.position[1]),
                    size: Vec2::new(appearance.size[0], appearance.size[1]),
                    enabled: node.enabled,
                    property: node.property.clone(),
                    format_text_arguments: node.format_text_arguments,
                    pin_ids: node.pins.clone(),
                    dynamic_pins: node.dynamic_pins.clone(),
                }
            })
            .collect();
        let mut editor = Self::from_document_parts(CanvasView::default(), nodes, Vec::new());
        editor.presentation = data.presentation.clone();
        for edge in &data.connections {
            let source = editor
                .node(edge.from_node)
                .and_then(|node| node.pin_index(edge.from_pin))
                .ok_or(crate::DefinitionError::InvalidConnection)?;
            let target = editor
                .node(edge.to_node)
                .and_then(|node| node.pin_index(edge.to_pin))
                .ok_or(crate::DefinitionError::InvalidConnection)?;
            editor
                .connect(edge.from_node, source, edge.to_node, target)
                .map_err(|_| crate::DefinitionError::InvalidConnection)?;
        }
        Ok(editor)
    }

    /// Compile data dependencies and execution-pin connections into the
    /// blueprint runtime IR. BeginPlay is the sole entry point; Branch selects
    /// one execution output and Delay resumes through `completed`.
    pub fn compile_runtime_graph(&self) -> Result<CompiledBlueprint, CompileError> {
        self.compile_editor_graph()
    }

    fn compile_editor_graph(&self) -> Result<CompiledBlueprint, CompileError> {
        let mut graph = Graph::new();
        let mut entries = Vec::new();

        for node in self.nodes.iter().filter(|node| node.enabled) {
            let runtime_id = runtime_node_id(node.id);
            let runtime_kind = runtime_kind_for_node(node)?;
            let mut runtime_node = Node::new(&runtime_id, runtime_kind);
            runtime_node.label = Some(node.title.clone());
            graph.add_node(runtime_node);

            let default_values = match (&node.template, &node.property) {
                (NodeTemplate::PrintString, NodeProperty::PrintString(settings)) => {
                    vec![
                        ("in", Value::Str(settings.text.clone())),
                        ("print_to_screen", Value::Bool(settings.print_to_screen)),
                        ("print_to_log", Value::Bool(settings.print_to_log)),
                        ("text_color", Value::Color(settings.color.rgba())),
                        ("duration", Value::Float(settings.duration)),
                        ("key", Value::Name(settings.key.clone())),
                    ]
                }
                (NodeTemplate::Branch, NodeProperty::Boolean(value)) => {
                    vec![("condition", Value::Bool(*value))]
                }
                (NodeTemplate::Delay, NodeProperty::Duration(value))
                    if blueprint::execution::checked_duration(*value).is_ok() =>
                {
                    vec![("duration", Value::Float(*value))]
                }
                (NodeTemplate::PrintString | NodeTemplate::Branch | NodeTemplate::Delay, _) => {
                    return Err(CompileError::InvalidProperty(node.id));
                }
                _ => Vec::new(),
            };
            for (input_pin, value) in default_values {
                let default_id = format!("{runtime_id}_{input_pin}_default");
                graph.add_node(Node::new(&default_id, RuntimeNodeKind::Const { value }));
                graph
                    .connect(&default_id, "out", &runtime_id, input_pin)
                    .map_err(CompileError::InvalidConnection)?;
            }
            if let (NodeTemplate::FormatText, NodeProperty::Text(format)) =
                (node.template, &node.property)
            {
                for (pin, value) in
                    std::iter::once(("format".to_string(), Value::Str(format.clone()))).chain(
                        (0..node.format_text_arguments)
                            .map(|index| (format!("arg{index}"), Value::Str(String::new()))),
                    )
                {
                    let id = format!("{runtime_id}_{pin}_default");
                    graph.add_node(Node::new(&id, RuntimeNodeKind::Const { value }));
                    graph
                        .connect(&id, "out", &runtime_id, &pin)
                        .map_err(CompileError::InvalidConnection)?;
                }
            }
            if node.template == NodeTemplate::Append {
                for pin in ["a", "b"] {
                    let id = format!("{runtime_id}_{pin}_default");
                    graph.add_node(Node::new(
                        &id,
                        RuntimeNodeKind::Const {
                            value: Value::Str(String::new()),
                        },
                    ));
                    graph
                        .connect(&id, "out", &runtime_id, pin)
                        .map_err(CompileError::InvalidConnection)?;
                }
            }
            if node.template == NodeTemplate::BeginPlay {
                entries.push(runtime_id);
            }
        }

        for connection in self
            .connections
            .iter()
            .filter(|connection| connection.data_type != PinType::Flow)
        {
            let Some(from_node) = self.node(connection.from_node) else {
                continue;
            };
            let Some(to_node) = self.node(connection.to_node) else {
                continue;
            };
            if !from_node.enabled || !to_node.enabled {
                continue;
            }
            let Some(from_pin) = runtime_output_pin(from_node, connection.from_pin) else {
                continue;
            };
            let Some(to_pin) = runtime_input_pin(to_node, connection.to_pin) else {
                continue;
            };
            graph
                .connect(
                    &runtime_node_id(connection.from_node),
                    from_pin,
                    &runtime_node_id(connection.to_node),
                    &to_pin,
                )
                .map_err(CompileError::InvalidConnection)?;
        }

        let entry = match entries.as_slice() {
            [] => return Err(CompileError::NoExecutableNode),
            [entry] => entry.clone(),
            _ => return Err(CompileError::MultipleBeginPlay),
        };

        let mut connected_outputs = HashSet::new();
        for connection in self
            .connections
            .iter()
            .filter(|connection| connection.data_type == PinType::Flow)
        {
            let from_node = self.node(connection.from_node).ok_or_else(|| {
                CompileError::InvalidControlFlow(format!(
                    "source node {} not found",
                    connection.from_node
                ))
            })?;
            let to_node = self.node(connection.to_node).ok_or_else(|| {
                CompileError::InvalidControlFlow(format!(
                    "target node {} not found",
                    connection.to_node
                ))
            })?;
            if !from_node.enabled || !to_node.enabled {
                continue;
            }
            let from_pin = runtime_execution_output_pin(from_node.template, connection.from_pin)
                .ok_or_else(|| {
                    CompileError::InvalidControlFlow(format!(
                        "invalid execution output on node {}",
                        from_node.id
                    ))
                })?;
            if runtime_execution_input_pin(to_node.template, connection.to_pin).is_none() {
                return Err(CompileError::InvalidControlFlow(format!(
                    "invalid execution input on node {}",
                    to_node.id
                )));
            }
            if !connected_outputs.insert((connection.from_node, connection.from_pin)) {
                return Err(CompileError::InvalidControlFlow(format!(
                    "execution output {}.{} has multiple targets",
                    from_node.id, from_pin
                )));
            }
            graph
                .connect_execution(
                    &runtime_node_id(connection.from_node),
                    from_pin,
                    &runtime_node_id(connection.to_node),
                )
                .map_err(CompileError::InvalidControlFlow)?;
        }

        graph.validate().map_err(CompileError::InvalidConnection)?;
        validate_control_flow(&graph, &entry)?;
        Ok(CompiledBlueprint { graph, entry })
    }
}

pub fn compile_graph_data(data: &crate::GraphData) -> Result<CompiledBlueprint, CompileError> {
    BlueprintEditor::from_graph_data(data)
        .map_err(|error| CompileError::InvalidConnection(error.to_string()))?
        .compile_editor_graph()
}
pub fn compile_definition_graph(
    definition: &crate::BlueprintDefinition,
    graph: crate::GraphId,
) -> Result<CompiledBlueprint, CompileError> {
    definition
        .validate(crate::DefinitionLimits::default())
        .map_err(|error| CompileError::InvalidConnection(error.to_string()))?;
    let data = definition
        .graph(graph)
        .ok_or_else(|| CompileError::InvalidConnection("graph not found in definition".into()))?;
    compile_graph_data(data)
}

fn validate_control_flow(graph: &Graph, entry: &str) -> Result<(), CompileError> {
    fn visit(
        graph: &Graph,
        node_id: &str,
        visiting: &mut HashSet<String>,
        visited: &mut HashSet<String>,
    ) -> Result<(), CompileError> {
        if visited.contains(node_id) {
            return Ok(());
        }
        if !visiting.insert(node_id.to_string()) {
            return Err(CompileError::InvalidControlFlow(format!(
                "execution cycle reaches {node_id}"
            )));
        }
        let node = graph
            .nodes
            .get(node_id)
            .ok_or_else(|| CompileError::InvalidControlFlow(format!("node {node_id} not found")))?;
        let required_outputs: &[&str] = match node.kind {
            RuntimeNodeKind::BeginPlay => &["then"],
            RuntimeNodeKind::Branch => &["true", "false"],
            RuntimeNodeKind::Delay => &["completed"],
            RuntimeNodeKind::ConsoleLog { .. } | RuntimeNodeKind::PrintString => &[],
            _ => {
                return Err(CompileError::InvalidControlFlow(format!(
                    "node {node_id} cannot be reached by an execution wire"
                )));
            }
        };
        for pin in required_outputs {
            let next = node.execution_outputs.get(*pin).ok_or_else(|| {
                CompileError::InvalidControlFlow(format!(
                    "required execution output {node_id}.{pin} is not connected"
                ))
            })?;
            visit(graph, next, visiting, visited)?;
        }
        for next in node.execution_outputs.values() {
            visit(graph, next, visiting, visited)?;
        }
        visiting.remove(node_id);
        visited.insert(node_id.to_string());
        Ok(())
    }

    visit(graph, entry, &mut HashSet::new(), &mut HashSet::new())
}

fn runtime_node_id(id: NodeId) -> String {
    format!("editor_{id}")
}

pub(crate) fn runtime_kind_for_node(node: &BlueprintNode) -> Result<RuntimeNodeKind, CompileError> {
    let runtime_kind = match node.template {
        NodeTemplate::BeginPlay | NodeTemplate::FunctionEntry => RuntimeNodeKind::BeginPlay,
        NodeTemplate::Branch => RuntimeNodeKind::Branch,
        NodeTemplate::Delay => RuntimeNodeKind::Delay,
        NodeTemplate::Float => match node.property {
            NodeProperty::Float(value) => RuntimeNodeKind::Const {
                value: Value::Float(value),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::Integer => match node.property {
            NodeProperty::Integer(value) => RuntimeNodeKind::Const {
                value: Value::Int(value),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::Boolean => match node.property {
            NodeProperty::Boolean(value) => RuntimeNodeKind::Const {
                value: Value::Bool(value),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::String => match &node.property {
            NodeProperty::Text(value) => RuntimeNodeKind::Const {
                value: Value::Str(value.clone()),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::Text => match &node.property {
            NodeProperty::Text(value) => RuntimeNodeKind::Const {
                value: Value::Text(value.clone()),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::Name => match &node.property {
            NodeProperty::Text(value) => RuntimeNodeKind::Const {
                value: Value::Name(value.clone()),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::Color => match node.property {
            NodeProperty::Color(value) => RuntimeNodeKind::Const {
                value: Value::Color(value),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::Vector => match node.property {
            NodeProperty::Vector(value) => RuntimeNodeKind::Const {
                value: Value::Vector(value),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::Object => match &node.property {
            NodeProperty::Object(value) => RuntimeNodeKind::Const {
                value: Value::Object(value.clone()),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::Add => RuntimeNodeKind::Add,
        NodeTemplate::Multiply => RuntimeNodeKind::Mul,
        NodeTemplate::PrintString => match &node.property {
            NodeProperty::PrintString(settings)
                if blueprint::execution::checked_duration(settings.duration).is_ok() =>
            {
                RuntimeNodeKind::PrintString
            }
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::FormatText => RuntimeNodeKind::FormatText {
            arguments: node.format_text_arguments,
        },
        NodeTemplate::Append => RuntimeNodeKind::Append,
        _ => return Err(CompileError::InvalidProperty(node.id)),
    };

    Ok(runtime_kind)
}

fn runtime_output_pin(node: &BlueprintNode, pin: usize) -> Option<&'static str> {
    match (node.template, pin) {
        (
            NodeTemplate::Boolean
            | NodeTemplate::Integer
            | NodeTemplate::Float
            | NodeTemplate::String
            | NodeTemplate::Text
            | NodeTemplate::Name
            | NodeTemplate::Color
            | NodeTemplate::Vector
            | NodeTemplate::Object,
            0,
        ) => Some("out"),
        (NodeTemplate::Add, 2) => Some("sum"),
        (NodeTemplate::Multiply, 2) => Some("prod"),
        (NodeTemplate::FormatText, pin) if pin == node.format_text_arguments + 1 => Some("out"),
        (NodeTemplate::Append, 2) => Some("out"),
        _ => None,
    }
}

fn runtime_input_pin(node: &BlueprintNode, pin: usize) -> Option<String> {
    match (node.template, pin) {
        (NodeTemplate::Add | NodeTemplate::Multiply, 0) => Some("lhs".into()),
        (NodeTemplate::Add | NodeTemplate::Multiply, 1) => Some("rhs".into()),
        (NodeTemplate::PrintString, 1) => Some("in".into()),
        (NodeTemplate::PrintString, 2) => Some("print_to_screen".into()),
        (NodeTemplate::PrintString, 3) => Some("print_to_log".into()),
        (NodeTemplate::PrintString, 4) => Some("text_color".into()),
        (NodeTemplate::PrintString, 5) => Some("duration".into()),
        (NodeTemplate::PrintString, 6) => Some("key".into()),
        (NodeTemplate::Branch, 1) => Some("condition".into()),
        (NodeTemplate::Delay, 1) => Some("duration".into()),
        (NodeTemplate::Append, 0) => Some("a".into()),
        (NodeTemplate::Append, 1) => Some("b".into()),
        (NodeTemplate::FormatText, 0) => Some("format".into()),
        (NodeTemplate::FormatText, index) if (1..=node.format_text_arguments).contains(&index) => {
            Some(format!("arg{}", index - 1))
        }
        _ => None,
    }
}

fn runtime_execution_output_pin(template: NodeTemplate, pin: usize) -> Option<&'static str> {
    match (template, pin) {
        (NodeTemplate::BeginPlay, 0) | (NodeTemplate::PrintString, 7) => Some("then"),
        (NodeTemplate::Branch, 2) => Some("true"),
        (NodeTemplate::Branch, 3) => Some("false"),
        (NodeTemplate::Delay, 2) => Some("completed"),
        _ => None,
    }
}

fn runtime_execution_input_pin(template: NodeTemplate, pin: usize) -> Option<&'static str> {
    match (template, pin) {
        (NodeTemplate::Branch | NodeTemplate::PrintString | NodeTemplate::Delay, 0) => Some("exec"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_pointer_anchor_stable() {
        let mut view = CanvasView::default();
        let viewport = Vec2::new(220.0, 52.0);
        let pointer = Vec2::new(650.0, 400.0);
        let before = view.screen_to_canvas(pointer, viewport);
        view.zoom_at(pointer, viewport, 1.5);
        let after = view.screen_to_canvas(pointer, viewport);
        assert!((before.x - after.x).abs() < 0.001);
        assert!((before.y - after.y).abs() < 0.001);
    }

    #[test]
    fn select_and_move_node() {
        let mut editor = BlueprintEditor::new();
        let id = editor.add_node(NodeTemplate::Add, Vec2::new(20.0, 30.0));
        assert_eq!(editor.select_at(Vec2::new(40.0, 50.0)), Some(id));
        assert!(editor.move_node(id, Vec2::new(100.0, 120.0)));
        assert_eq!(editor.node(id).unwrap().position, Vec2::new(100.0, 120.0));
    }

    #[test]
    fn connection_rules_reject_incompatible_types() {
        let mut editor = BlueprintEditor::new();
        let float = editor.add_node(NodeTemplate::Float, Vec2::ZERO);
        let branch = editor.add_node(NodeTemplate::Branch, Vec2::new(300.0, 0.0));
        let error = editor.connect(float, 0, branch, 1).unwrap_err();
        assert_eq!(
            error,
            ConnectionError::TypeMismatch {
                from: PinType::Number,
                to: PinType::Boolean,
            }
        );
    }

    #[test]
    fn print_string_exposes_ue_typed_pins() {
        let pins = NodeTemplate::PrintString.pins();
        assert_eq!(pins.len(), 8);
        assert_eq!(
            pins.iter().map(|pin| pin.data_type).collect::<Vec<_>>(),
            vec![
                PinType::Flow,
                PinType::String,
                PinType::Boolean,
                PinType::Boolean,
                PinType::Color,
                PinType::Number,
                PinType::Name,
                PinType::Flow,
            ]
        );
        assert_eq!(pins[0].direction, PinDirection::Input);
        assert_eq!(pins[7].direction, PinDirection::Output);
    }

    #[test]
    fn basic_data_nodes_compile_to_their_runtime_values() {
        let mut editor = BlueprintEditor::default();
        let nodes = [
            (NodeTemplate::Boolean, blueprint::ValueType::Bool),
            (NodeTemplate::Integer, blueprint::ValueType::Int),
            (NodeTemplate::String, blueprint::ValueType::Str),
            (NodeTemplate::Text, blueprint::ValueType::Text),
            (NodeTemplate::Name, blueprint::ValueType::Name),
            (NodeTemplate::Color, blueprint::ValueType::Color),
            (NodeTemplate::Vector, blueprint::ValueType::Vector),
            (NodeTemplate::Object, blueprint::ValueType::Object),
        ]
        .map(|(template, ty)| (editor.add_node(template, Vec2::ZERO), ty));

        let compiled = editor.compile_runtime_graph().unwrap();
        for (id, ty) in nodes {
            assert_eq!(
                compiled
                    .graph
                    .nodes
                    .get(&runtime_node_id(id))
                    .unwrap()
                    .output_type("out"),
                ty
            );
        }
    }

    #[test]
    fn format_text_starts_with_one_argument_and_can_add_more() {
        let mut editor = BlueprintEditor::new();
        let format = editor.add_node(NodeTemplate::FormatText, Vec2::ZERO);
        let node = editor.node(format).unwrap();
        assert_eq!(node.pin_count(), 3);
        assert_eq!(node.pin(0).unwrap().id, "format");
        assert_eq!(node.pin(1).unwrap().id, "arg0");
        assert_eq!(node.pin(1).unwrap().label, "{0}");
        assert_eq!(node.pin(2).unwrap().id, "out");

        assert!(editor.add_format_text_argument(format));
        let node = editor.node(format).unwrap();
        assert_eq!(node.format_text_arguments, 2);
        assert_eq!(node.pin_count(), 4);
        assert_eq!(node.pin(3).unwrap().direction, PinDirection::Output);
        assert!(!editor.add_format_text_argument(NodeId::from_bytes([255; 16]).unwrap()));
    }

    #[test]
    fn format_and_append_compile_their_string_pin_names() {
        let mut editor = BlueprintEditor::default();
        let format_id = editor.add_node(NodeTemplate::FormatText, Vec2::ZERO);
        let append = editor.add_node(NodeTemplate::Append, Vec2::ZERO);
        editor.add_format_text_argument(format_id);
        editor.connect(format_id, 3, append, 0).unwrap();

        let compiled = editor.compile_runtime_graph().unwrap();
        let format = compiled
            .graph
            .nodes
            .get(&runtime_node_id(format_id))
            .unwrap();
        assert!(matches!(
            format.kind,
            RuntimeNodeKind::FormatText { arguments: 2 }
        ));
        assert!(format.inputs.contains_key("format"));
        assert!(format.inputs.contains_key("arg0"));
        assert!(format.inputs.contains_key("arg1"));
        let append = compiled.graph.nodes.get(&runtime_node_id(append)).unwrap();
        assert_eq!(
            append.inputs.get("a").unwrap().0,
            runtime_node_id(format_id)
        );
    }

    #[test]
    fn default_graph_contains_typed_connections() {
        let editor = BlueprintEditor::default();
        assert_eq!(editor.nodes.len(), 5);
        assert_eq!(editor.connections.len(), 4);
        assert!(editor.selected_node().is_some());
    }

    #[test]
    fn disconnect_pin_removes_all_links_from_output_pin() {
        let mut editor = BlueprintEditor::new();
        let begin = editor.add_node(NodeTemplate::Float, Vec2::ZERO);
        let first = editor.add_node(NodeTemplate::Add, Vec2::ZERO);
        let second = editor.add_node(NodeTemplate::Add, Vec2::ZERO);
        editor.connect(begin, 0, first, 0).unwrap();
        editor.connect(begin, 0, second, 0).unwrap();

        assert_eq!(editor.disconnect_pin(begin, 0), Ok(2));
        assert!(editor.connections.is_empty());
        assert_eq!(editor.disconnect_pin(begin, 0), Ok(0));
    }

    #[test]
    fn disconnect_pin_only_removes_selected_input_link() {
        let mut editor = BlueprintEditor::new();
        let first = editor.add_node(NodeTemplate::Float, Vec2::ZERO);
        let second = editor.add_node(NodeTemplate::Float, Vec2::ZERO);
        let add = editor.add_node(NodeTemplate::Add, Vec2::ZERO);
        editor.connect(first, 0, add, 0).unwrap();
        editor.connect(second, 0, add, 1).unwrap();

        assert_eq!(editor.disconnect_pin(add, 0), Ok(1));
        assert_eq!(editor.connections.len(), 1);
        assert_eq!(editor.connections[0].to_pin, 1);
    }

    #[test]
    fn default_editor_graph_compiles_and_executes_current_values() {
        use std::time::Duration;

        use blueprint::{ExecutionContext, Executor, FlowExecution, FlowStatus};

        let editor = BlueprintEditor::default();
        let compiled = editor.compile_runtime_graph().unwrap();
        let mut context = ExecutionContext::default();
        let mut execution = FlowExecution::new(&compiled.entry);
        let status = Executor::new(&compiled.graph)
            .advance_flow(&mut execution, &mut context, Duration::ZERO)
            .unwrap();
        assert_eq!(status, FlowStatus::Complete(Value::Str("3".into())));
        assert_eq!(context.console_messages, vec!["3"]);
        assert_eq!(context.screen_messages[0].text, "3");
        let print = compiled
            .graph
            .nodes
            .values()
            .find(|node| matches!(&node.kind, RuntimeNodeKind::PrintString))
            .unwrap();
        assert_eq!(print.inputs.len(), 6);
        assert_eq!(
            print.input_type("print_to_screen"),
            blueprint::ValueType::Bool
        );
        assert_eq!(print.input_type("text_color"), blueprint::ValueType::Color);
        assert_eq!(print.input_type("duration"), blueprint::ValueType::Float);
        assert_eq!(print.input_type("key"), blueprint::ValueType::Name);
    }

    #[test]
    fn branch_condition_selects_only_one_execution_path() {
        use std::time::Duration;

        use blueprint::{ExecutionContext, Executor, FlowExecution, FlowStatus};

        let mut editor = BlueprintEditor::new();
        let begin = editor.add_node(NodeTemplate::BeginPlay, Vec2::ZERO);
        let branch = editor.add_node(NodeTemplate::Branch, Vec2::ZERO);
        let true_print = editor.add_node(NodeTemplate::PrintString, Vec2::ZERO);
        let false_print = editor.add_node(NodeTemplate::PrintString, Vec2::ZERO);
        editor.node_mut(branch).unwrap().property = NodeProperty::Boolean(false);
        if let NodeProperty::PrintString(settings) =
            &mut editor.node_mut(true_print).unwrap().property
        {
            settings.text = "true".into();
        }
        if let NodeProperty::PrintString(settings) =
            &mut editor.node_mut(false_print).unwrap().property
        {
            settings.text = "false".into();
        }
        editor.connect(begin, 0, branch, 0).unwrap();
        editor.connect(branch, 2, true_print, 0).unwrap();
        editor.connect(branch, 3, false_print, 0).unwrap();

        let compiled = editor.compile_runtime_graph().unwrap();
        let mut context = ExecutionContext::default();
        let mut execution = FlowExecution::new(&compiled.entry);
        let status = Executor::new(&compiled.graph)
            .advance_flow(&mut execution, &mut context, Duration::ZERO)
            .unwrap();

        assert_eq!(status, FlowStatus::Complete(Value::Str("false".into())));
        assert_eq!(context.console_messages, vec!["false"]);
        assert_eq!(
            context.flow_trace,
            vec![
                runtime_node_id(begin),
                runtime_node_id(branch),
                runtime_node_id(false_print)
            ]
        );
    }

    #[test]
    fn delay_resumes_through_completed_pin_after_elapsed_duration() {
        use std::time::Duration;

        use blueprint::{ExecutionContext, Executor, FlowExecution, FlowStatus};

        let mut editor = BlueprintEditor::new();
        let begin = editor.add_node(NodeTemplate::BeginPlay, Vec2::ZERO);
        let delay = editor.add_node(NodeTemplate::Delay, Vec2::ZERO);
        let print = editor.add_node(NodeTemplate::PrintString, Vec2::ZERO);
        editor.node_mut(delay).unwrap().property = NodeProperty::Duration(0.5);
        if let NodeProperty::PrintString(settings) = &mut editor.node_mut(print).unwrap().property {
            settings.text = "continued".into();
        }
        editor.connect(begin, 0, delay, 0).unwrap();
        editor.connect(delay, 2, print, 0).unwrap();

        let compiled = editor.compile_runtime_graph().unwrap();
        let mut context = ExecutionContext::default();
        let mut execution = FlowExecution::new(&compiled.entry);
        let mut executor = Executor::new(&compiled.graph);
        assert_eq!(
            executor
                .advance_flow(&mut execution, &mut context, Duration::ZERO)
                .unwrap(),
            FlowStatus::Delayed(Duration::from_millis(500))
        );
        assert!(context.console_messages.is_empty());
        assert!(matches!(
            executor
                .advance_flow(&mut execution, &mut context, Duration::from_millis(499))
                .unwrap(),
            FlowStatus::Delayed(_)
        ));
        assert_eq!(
            executor
                .advance_flow(&mut execution, &mut context, Duration::from_millis(1))
                .unwrap(),
            FlowStatus::Complete(Value::Str("continued".into()))
        );
        assert_eq!(context.console_messages, vec!["continued"]);
    }

    #[test]
    fn compile_rejects_incomplete_branch_control_flow() {
        let mut editor = BlueprintEditor::new();
        let begin = editor.add_node(NodeTemplate::BeginPlay, Vec2::ZERO);
        let branch = editor.add_node(NodeTemplate::Branch, Vec2::ZERO);
        let print = editor.add_node(NodeTemplate::PrintString, Vec2::ZERO);
        editor.connect(begin, 0, branch, 0).unwrap();
        editor.connect(branch, 2, print, 0).unwrap();

        let error = editor.compile_runtime_graph().unwrap_err();
        assert!(matches!(error, CompileError::InvalidControlFlow(_)));
    }

    #[test]
    fn data_node_display_preserves_authored_numeric_precision() {
        assert_eq!(NodeProperty::Float(2.57).display_value(), "2.57");
        assert_eq!(NodeProperty::Duration(0.125).display_value(), "0.125 s");
        assert_eq!(
            NodeProperty::Vector([1.25, -2.5, 3.75]).display_value(),
            "X 1.25 Y -2.5 Z 3.75"
        );
        assert_eq!(
            NodeProperty::Color([0.1, 0.2, 0.3, 0.4]).display_value(),
            "R 0.1 G 0.2 B 0.3 A 0.4"
        );
    }
}
