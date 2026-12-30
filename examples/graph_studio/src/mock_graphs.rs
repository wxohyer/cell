//! Domain-agnostic mock graph scenarios for `graph_studio` (zero blueprint/db/vm deps).

use std::collections::HashMap;

use graph_canvas::{
    ConnectDecision, GraphCommand, GraphCommentView, GraphDiagnosticBadge, GraphHostDelegate,
    GraphId, GraphNodeView, GraphPinView, GraphViewModel, GraphWireView, NodeKey, PinDirection,
    PinKey, PinShape, RerouteAnchor, RerouteKey, WireKey, WireKind,
};
use math::{Color32, Rect, Vec2};

/// In-memory domain-agnostic mock graph implementing both [`GraphViewModel`] and [`GraphHostDelegate`].
pub struct MockGraph {
    pub id: GraphId,
    pub revision: u64,
    pub nodes: Vec<GraphNodeView>,
    pub wires: Vec<GraphWireView>,
    pub comments: Vec<GraphCommentView>,
    pub diagnostics: Vec<GraphDiagnosticBadge>,
    pub command_log: Vec<GraphCommand>,
    next_reroute_id: u64,
    next_wire_id: u64,
}

impl MockGraph {
    pub fn wire_lab() -> Self {
        let mut g = Self {
            id: GraphId(1),
            revision: 1,
            nodes: Vec::new(),
            wires: Vec::new(),
            comments: Vec::new(),
            diagnostics: Vec::new(),
            command_log: Vec::new(),
            next_reroute_id: 1000,
            next_wire_id: 500,
        };

        g.comments.push(GraphCommentView {
            key: NodeKey(900),
            title: "Wire Lab · OBB sdSegment + Early-Z + Teardrop Orb".into(),
            rect: Rect::from_min_max(Vec2::new(-40.0, -50.0), Vec2::new(860.0, 440.0)),
            tint: Color32::from_rgba_unmultiplied(64, 130, 224, 42),
            selected: false,
        });

        let make_pin = |id: u64, node: u64, dir: PinDirection, label: &str, tag: &str, color: Color32, shape: PinShape| {
            GraphPinView {
                key: PinKey(id),
                node: NodeKey(node),
                direction: dir,
                label: label.into(),
                type_tag: tag.into(),
                color,
                shape,
                connected: true,
                has_inline_slot: false,
                local_offset: None,
            }
        };

        // Node 1: Event Source
        g.nodes.push(GraphNodeView {
            key: NodeKey(1),
            title: "On Tick".into(),
            subtitle: Some("Event Source".into()),
            category: "Flow".into(),
            position: Vec2::new(20.0, 40.0),
            size: Vec2::new(190.0, 140.0),
            header_color: Color32::from_rgb(206, 68, 86),
            body_color: None,
            selected: false,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![],
            outputs: vec![
                make_pin(11, 1, PinDirection::Output, "Exec", "exec", Color32::from_rgb(238, 244, 255), PinShape::ExecArrow),
                make_pin(12, 1, PinDirection::Output, "DeltaSec", "float", Color32::from_rgb(76, 209, 132), PinShape::Circle),
                make_pin(13, 1, PinDirection::Output, "Position", "vec3", Color32::from_rgb(245, 194, 66), PinShape::Diamond),
            ],
        });

        // Node 2: Curve Solver
        g.nodes.push(GraphNodeView {
            key: NodeKey(2),
            title: "De Casteljau Solver".into(),
            subtitle: Some("Adaptive Flatness".into()),
            category: "Math".into(),
            position: Vec2::new(320.0, 20.0),
            size: Vec2::new(220.0, 165.0),
            header_color: Color32::from_rgb(56, 146, 224),
            body_color: None,
            selected: true,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![
                make_pin(21, 2, PinDirection::Input, "Exec", "exec", Color32::from_rgb(238, 244, 255), PinShape::ExecArrow),
                make_pin(22, 2, PinDirection::Input, "Delta", "float", Color32::from_rgb(76, 209, 132), PinShape::Circle),
                make_pin(23, 2, PinDirection::Input, "Origin", "vec3", Color32::from_rgb(245, 194, 66), PinShape::Diamond),
            ],
            outputs: vec![
                make_pin(24, 2, PinDirection::Output, "Next", "exec", Color32::from_rgb(238, 244, 255), PinShape::ExecArrow),
                make_pin(25, 2, PinDirection::Output, "Samples", "stream", Color32::from_rgb(92, 184, 255), PinShape::Square),
                make_pin(26, 2, PinDirection::Output, "Fault", "error", Color32::from_rgb(246, 68, 76), PinShape::Circle),
            ],
        });

        // Node 3: Sink Output
        g.nodes.push(GraphNodeView {
            key: NodeKey(3),
            title: "Render Output".into(),
            subtitle: Some("Premultiplied Alpha".into()),
            category: "Output".into(),
            position: Vec2::new(620.0, 150.0),
            size: Vec2::new(205.0, 155.0),
            header_color: Color32::from_rgb(138, 92, 232),
            body_color: None,
            selected: false,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![
                make_pin(31, 3, PinDirection::Input, "Exec", "exec", Color32::from_rgb(238, 244, 255), PinShape::ExecArrow),
                make_pin(32, 3, PinDirection::Input, "Stream", "stream", Color32::from_rgb(92, 184, 255), PinShape::Square),
                make_pin(33, 3, PinDirection::Input, "Diagnostic", "error", Color32::from_rgb(246, 68, 76), PinShape::Circle),
            ],
            outputs: vec![],
        });

        // Node 4: Lower Branch (demonstrates Reroute & feedback curves)
        g.nodes.push(GraphNodeView {
            key: NodeKey(4),
            title: "Spring Monitor".into(),
            subtitle: Some("Overscroll Probe".into()),
            category: "Camera".into(),
            position: Vec2::new(280.0, 260.0),
            size: Vec2::new(200.0, 125.0),
            header_color: Color32::from_rgb(46, 178, 140),
            body_color: None,
            selected: false,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![
                make_pin(41, 4, PinDirection::Input, "Delta", "float", Color32::from_rgb(76, 209, 132), PinShape::Circle),
            ],
            outputs: vec![
                make_pin(42, 4, PinDirection::Output, "Velocity", "vec3", Color32::from_rgb(245, 194, 66), PinShape::Diamond),
            ],
        });

        g.wires = vec![
            GraphWireView {
                key: WireKey(1),
                from_pin: PinKey(11),
                to_pin: PinKey(21),
                from_node: NodeKey(1),
                to_node: NodeKey(2),
                kind: WireKind::Exec,
                color: Color32::from_rgb(238, 244, 255),
                selected: false,
                hovered: false,
                has_error: false,
                dimmed: false,
                pulse_u: Some(0.25),
                reroutes: vec![],
            },
            GraphWireView {
                key: WireKey(2),
                from_pin: PinKey(12),
                to_pin: PinKey(22),
                from_node: NodeKey(1),
                to_node: NodeKey(2),
                kind: WireKind::Data,
                color: Color32::from_rgb(76, 209, 132),
                selected: true,
                hovered: false,
                has_error: false,
                dimmed: false,
                pulse_u: Some(0.6),
                reroutes: vec![],
            },
            GraphWireView {
                key: WireKey(3),
                from_pin: PinKey(13),
                to_pin: PinKey(23),
                from_node: NodeKey(1),
                to_node: NodeKey(2),
                kind: WireKind::Data,
                color: Color32::from_rgb(245, 194, 66),
                selected: false,
                hovered: false,
                has_error: false,
                dimmed: false,
                pulse_u: None,
                reroutes: vec![],
            },
            GraphWireView {
                key: WireKey(4),
                from_pin: PinKey(24),
                to_pin: PinKey(31),
                from_node: NodeKey(2),
                to_node: NodeKey(3),
                kind: WireKind::Exec,
                color: Color32::from_rgb(238, 244, 255),
                selected: false,
                hovered: false,
                has_error: false,
                dimmed: false,
                pulse_u: Some(0.42),
                reroutes: vec![RerouteAnchor {
                    key: RerouteKey(1),
                    position: Vec2::new(575.0, 110.0),
                }],
            },
            GraphWireView {
                key: WireKey(5),
                from_pin: PinKey(25),
                to_pin: PinKey(32),
                from_node: NodeKey(2),
                to_node: NodeKey(3),
                kind: WireKind::Data,
                color: Color32::from_rgb(92, 184, 255),
                selected: false,
                hovered: false,
                has_error: false,
                dimmed: false,
                pulse_u: Some(0.78),
                reroutes: vec![],
            },
            GraphWireView {
                key: WireKey(6),
                from_pin: PinKey(26),
                to_pin: PinKey(33),
                from_node: NodeKey(2),
                to_node: NodeKey(3),
                kind: WireKind::Data,
                color: Color32::from_rgb(246, 68, 76),
                selected: false,
                hovered: false,
                has_error: true,
                dimmed: false,
                pulse_u: Some(0.15),
                reroutes: vec![],
            },
            GraphWireView {
                key: WireKey(7),
                from_pin: PinKey(12),
                to_pin: PinKey(41),
                from_node: NodeKey(1),
                to_node: NodeKey(4),
                kind: WireKind::Data,
                color: Color32::from_rgb(76, 209, 132),
                selected: false,
                hovered: false,
                has_error: false,
                dimmed: false,
                pulse_u: None,
                reroutes: vec![],
            },
        ];

        g.diagnostics.push(GraphDiagnosticBadge::error_on_wire(
            WireKey(6),
            "DIAG-ERR",
            "Simulated error channel highlight",
        ));

        g
    }

    /// Computes canonical world-space pin positions for all nodes (at `zoom = 1.0`).
    pub fn compute_pin_positions(&self) -> HashMap<PinKey, Vec2> {
        let mut map = HashMap::new();
        for node in &self.nodes {
            let header_h = 34.0;
            let row_gap = 26.0;
            for (idx, pin) in node.inputs.iter().enumerate() {
                let pos = pin.local_offset.map(|o| node.position + o).unwrap_or_else(|| {
                    Vec2::new(node.position.x + 8.0, node.position.y + header_h + 18.0 + idx as f32 * row_gap)
                });
                map.insert(pin.key, pos);
            }
            for (idx, pin) in node.outputs.iter().enumerate() {
                let pos = pin.local_offset.map(|o| node.position + o).unwrap_or_else(|| {
                    Vec2::new(
                        node.position.x + node.size.x - 8.0,
                        node.position.y + header_h + 18.0 + idx as f32 * row_gap,
                    )
                });
                map.insert(pin.key, pos);
            }
        }
        map
    }

    /// Computes world-space bounding box of all nodes and comments.
    pub fn content_bounds(&self) -> Option<Rect> {
        if self.nodes.is_empty() && self.comments.is_empty() {
            return None;
        }
        let mut min = Vec2::new(f32::INFINITY, f32::INFINITY);
        let mut max = Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
        for n in &self.nodes {
            let r = n.world_rect();
            min = Vec2::new(min.x.min(r.min.x), min.y.min(r.min.y));
            max = Vec2::new(max.x.max(r.max.x), max.y.max(r.max.y));
        }
        for c in &self.comments {
            min = Vec2::new(min.x.min(c.rect.min.x), min.y.min(c.rect.min.y));
            max = Vec2::new(max.x.max(c.rect.max.x), max.y.max(c.rect.max.y));
        }
        Some(Rect::from_min_max(min, max))
    }

    /// Advances animated pulse orbs at uniform normalized arc-length speed.
    pub fn advance_pulses(&mut self, dt: f32) {
        let step = dt * 0.42;
        for (i, wire) in self.wires.iter_mut().enumerate() {
            if let Some(u) = wire.pulse_u.as_mut() {
                let speed = 0.85 + (i % 3) as f32 * 0.15;
                *u = (*u + step * speed) % 1.0;
            }
        }
    }

    /// Toggles error highlight on wire #6 (for Wire Lab demo).
    pub fn toggle_error_demo(&mut self) {
        if let Some(w) = self.wires.iter_mut().find(|w| w.key == WireKey(6)) {
            w.has_error = !w.has_error;
            self.revision += 1;
        }
    }

    fn find_pin(&self, key: PinKey) -> Option<&GraphPinView> {
        for n in &self.nodes {
            if let Some(p) = n.inputs.iter().chain(n.outputs.iter()).find(|p| p.key == key) {
                return Some(p);
            }
        }
        None
    }
}

impl GraphViewModel for MockGraph {
    fn graph_id(&self) -> GraphId {
        self.id
    }

    fn revision(&self) -> u64 {
        self.revision
    }

    fn nodes(&self) -> &[GraphNodeView] {
        &self.nodes
    }

    fn wires(&self) -> &[GraphWireView] {
        &self.wires
    }

    fn comments(&self) -> &[GraphCommentView] {
        &self.comments
    }

    fn diagnostics(&self) -> &[GraphDiagnosticBadge] {
        &self.diagnostics
    }
}

impl GraphHostDelegate for MockGraph {
    fn can_connect(&self, from: PinKey, to: PinKey) -> ConnectDecision {
        if from == to {
            return ConnectDecision::Reject {
                reason: "Cannot connect pin to itself".into(),
            };
        }
        let (Some(a), Some(b)) = (self.find_pin(from), self.find_pin(to)) else {
            return ConnectDecision::Reject {
                reason: "Pin not found".into(),
            };
        };
        if a.node == b.node {
            return ConnectDecision::Reject {
                reason: "Cannot connect pins on the same node".into(),
            };
        }
        if a.direction == b.direction {
            return ConnectDecision::Reject {
                reason: "Directions must be Output -> Input".into(),
            };
        }
        if a.type_tag == b.type_tag {
            ConnectDecision::Allow
        } else if (a.type_tag == "float" && b.type_tag == "vec3")
            || (a.type_tag == "vec3" && b.type_tag == "float")
        {
            ConnectDecision::AllowWithConversion {
                label: format!("{} -> {}", a.type_tag, b.type_tag),
            }
        } else {
            ConnectDecision::Reject {
                reason: format!("Incompatible types: {} vs {}", a.type_tag, b.type_tag),
            }
        }
    }

    fn on_command(&mut self, command: GraphCommand) {
        self.command_log.push(command.clone());
        match command {
            GraphCommand::MoveNodes(moves) => {
                for (key, pos) in moves {
                    if let Some(n) = self.nodes.iter_mut().find(|n| n.key == key) {
                        n.position = pos;
                    }
                }
                self.revision += 1;
            }
            GraphCommand::InsertReroute {
                wire,
                segment_index,
                world_pos,
            } => {
                if let Some(w) = self.wires.iter_mut().find(|w| w.key == wire) {
                    let id = self.next_reroute_id;
                    self.next_reroute_id += 1;
                    let idx = segment_index.min(w.reroutes.len());
                    w.reroutes.insert(
                        idx,
                        RerouteAnchor {
                            key: RerouteKey(id),
                            position: world_pos,
                        },
                    );
                    self.revision += 1;
                }
            }
            GraphCommand::MoveReroute {
                wire,
                reroute,
                world_pos,
            } => {
                if let Some(w) = self.wires.iter_mut().find(|w| w.key == wire)
                    && let Some(rr) = w.reroutes.iter_mut().find(|r| r.key == reroute)
                {
                    rr.position = world_pos;
                    self.revision += 1;
                }
            }
            GraphCommand::ConnectPins { from, to } => {
                if let (Some(a), Some(b)) = (self.find_pin(from).cloned(), self.find_pin(to).cloned()) {
                    let id = self.next_wire_id;
                    self.next_wire_id += 1;
                    self.wires.push(GraphWireView {
                        key: WireKey(id),
                        from_pin: a.key,
                        to_pin: b.key,
                        from_node: a.node,
                        to_node: b.node,
                        kind: if a.type_tag == "exec" {
                            WireKind::Exec
                        } else {
                            WireKind::Data
                        },
                        color: a.color,
                        selected: false,
                        hovered: false,
                        has_error: false,
                        dimmed: false,
                        pulse_u: Some(0.0),
                        reroutes: Vec::new(),
                    });
                    self.revision += 1;
                }
            }
            GraphCommand::DisconnectWire(wire) => {
                self.wires.retain(|w| w.key != wire);
                self.revision += 1;
            }
            GraphCommand::DeleteSelection { nodes, wires } => {
                self.wires
                    .retain(|w| !wires.contains(&w.key) && !nodes.contains(&w.from_node) && !nodes.contains(&w.to_node));
                self.nodes.retain(|n| !nodes.contains(&n.key));
                self.revision += 1;
            }
            GraphCommand::Select { nodes, wires } => {
                for n in &mut self.nodes {
                    n.selected = nodes.contains(&n.key);
                }
                for w in &mut self.wires {
                    w.selected = wires.contains(&w.key);
                }
            }
            GraphCommand::OpenContextMenu { .. } | GraphCommand::Undo | GraphCommand::Redo => {}
        }
    }
}
