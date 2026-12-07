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
pub enum ConnectionError {
    NodeNotFound,
    PinNotFound,
    DirectionMismatch,
    TypeMismatch { from: PinType, to: PinType },
    SameNode,
}

pub use blueprint_compiler::node_lowering::CompileError;

#[derive(Debug)]
pub struct BlueprintEditor {
    pub presentation: crate::GraphPresentation,
    pub view: CanvasView,
    pub nodes: Vec<BlueprintNode>,
    pub connections: Vec<BlueprintConnection>,
    pub selected_node: Option<NodeId>,
}

impl Clone for BlueprintEditor {
    fn clone(&self) -> Self {
        crate::codec_work_observation::record_graph_clone(self);
        Self {
            presentation: self.presentation.clone(),
            view: self.view,
            nodes: self.nodes.clone(),
            connections: self.connections.clone(),
            selected_node: self.selected_node,
        }
    }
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
        self.add_node_with_id(SystemIdGenerator.generate(), template, position)
    }

    /// 已确认语义命令从完整请求身份派生 ID，保证持久重规划分配相同节点和 Pin。
    pub(crate) fn add_node_with_id(
        &mut self,
        id: NodeId,
        template: NodeTemplate,
        position: Vec2,
    ) -> NodeId {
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
        let Some(count) = self
            .node(id)
            .filter(|n| n.template == NodeTemplate::FormatText)
            .map(|n| n.format_text_arguments.saturating_add(1))
        else {
            return false;
        };
        self.set_format_text_arguments(id, count)
    }
    /// Resize Format Text inputs through the same target-only author layout
    /// used by Project PinShape. Connection indices are merely this view's DTO.
    pub fn set_format_text_arguments(&mut self, id: NodeId, count: usize) -> bool {
        let Some(node) = self.node(id) else {
            return false;
        };
        if node.template != NodeTemplate::FormatText {
            return false;
        }
        let old = node.format_text_arguments;
        let Some(pins) = format_text_pin_layout(&node.pin_ids, old, count, |_| {
            Ok::<_, std::convert::Infallible>(SystemIdGenerator.generate())
        })
        .expect("infallible editor Pin allocation") else {
            return false;
        };
        self.connections
            .retain(|edge| !(edge.to_node == id && edge.to_pin > count && edge.to_pin <= old));
        for edge in &mut self.connections {
            if edge.from_node == id && edge.from_pin == old + 1 {
                edge.from_pin = count + 1;
            }
        }
        let node = self.node_mut(id).expect("validated node");
        node.pin_ids = pins;
        node.format_text_arguments = count;
        node.size.y = format_text_height(node.size.y, old, count);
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
        let data_type = crate::wire_rules::validate_connection_shape(
            from_node,
            to_node,
            from_pin_def,
            to_pin_def,
        )?;
        let new = BlueprintConnection {
            from_node,
            from_pin,
            to_node,
            to_pin,
            data_type,
        };
        // 已有的同一合法连接不重排库存；重复确认可由 Project 验证为零历史。
        if self.connections.contains(&new) {
            return Ok(());
        }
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

/// Existing surviving inputs and output keep identity; only genuinely new
/// final slots invoke the caller's confirmed (or Draft) allocation source.
pub(crate) fn format_text_pin_layout<E>(
    current: &[BlueprintPinId],
    old: usize,
    new: usize,
    mut fresh: impl FnMut(usize) -> Result<BlueprintPinId, E>,
) -> Result<Option<Vec<BlueprintPinId>>, E> {
    if !(1..=8).contains(&old) || !(1..=8).contains(&new) || current.len() != old + 2 {
        return Ok(None);
    }
    let mut pins = Vec::with_capacity(new + 2);
    pins.extend_from_slice(&current[..=old.min(new)]);
    for index in old + 1..=new {
        pins.push(fresh(index)?);
    }
    pins.push(current[old + 1]);
    Ok(Some(pins))
}
pub(crate) fn format_text_height(mut height: f32, old: usize, new: usize) -> f32 {
    // Preserve the existing f32 operation order, including exact Undo witnesses.
    if new >= old {
        for _ in old..new {
            height += 28.;
        }
    } else {
        height -= (old - new) as f32 * 28.;
    }
    height
}
