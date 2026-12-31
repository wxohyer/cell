//! Domain-agnostic mock graph scenarios for `graph_studio` (zero blueprint/db/vm deps).
//!
//! Covers three distinct domains (Blueprint Flow, Shader Material Graph, Geometry Nodes)
//! plus scalable stress-test graphs (`200` / `1000` / `5000` wires).

use std::collections::{HashMap, HashSet};

use graph_canvas::{
    ConnectDecision, GraphCommand, GraphCommentView, GraphDiagnosticBadge, GraphHostDelegate,
    GraphId, GraphNodeView, GraphPinView, GraphViewModel, GraphWireView, NodeKey, PinDirection,
    PinKey, PinShape, RerouteAnchor, RerouteKey, WireKey, WireKind,
};
use math::{Color32, Rect, Vec2};

/// Mock domain presets proving `graph_canvas` is 100% domain-agnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MockDomain {
    BlueprintFlow,
    ShaderMaterial,
    GeometryNodes,
}

impl MockDomain {
    pub fn label(self) -> &'static str {
        match self {
            Self::BlueprintFlow => "Blueprint Flow",
            Self::ShaderMaterial => "Shader Material",
            Self::GeometryNodes => "Geometry Nodes",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::BlueprintFlow => Self::ShaderMaterial,
            Self::ShaderMaterial => Self::GeometryNodes,
            Self::GeometryNodes => Self::BlueprintFlow,
        }
    }
}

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
    /// Indices of wires with `pulse_u.is_some()` so `advance_pulses` skips non-pulsing wires.
    pulsing_wire_indices: Vec<usize>,
    /// Cached world content bounds invalidated only when `revision` changes.
    cached_content_bounds: Option<Rect>,
    cached_bounds_revision: u64,
}

fn make_pin(
    id: u64,
    node: u64,
    dir: PinDirection,
    label: &str,
    tag: &str,
    color: Color32,
    shape: PinShape,
    connected: bool,
    has_inline_slot: bool,
) -> GraphPinView {
    GraphPinView {
        key: PinKey(id),
        node: NodeKey(node),
        direction: dir,
        label: label.into(),
        type_tag: tag.into(),
        color,
        shape,
        connected,
        has_inline_slot,
        local_offset: None,
    }
}

impl MockGraph {
    fn empty(id: u64) -> Self {
        Self {
            id: GraphId(id),
            // Seed revision uniquely per graph ID so switching graphs always invalidates caches.
            revision: id.saturating_mul(1_000_000).saturating_add(1),
            nodes: Vec::new(),
            wires: Vec::new(),
            comments: Vec::new(),
            diagnostics: Vec::new(),
            command_log: Vec::new(),
            next_reroute_id: 100_000,
            next_wire_id: 100_000,
            pulsing_wire_indices: Vec::new(),
            cached_content_bounds: None,
            cached_bounds_revision: 0,
        }
    }

    fn rebuild_pulsing_index(&mut self) {
        self.pulsing_wire_indices.clear();
        for (i, w) in self.wires.iter().enumerate() {
            if w.pulse_u.is_some() {
                self.pulsing_wire_indices.push(i);
            }
        }
    }

    fn refresh_pin_connected_flags(&mut self) {
        let mut connected_pins = HashSet::with_capacity(self.wires.len() * 2);
        for w in &self.wires {
            connected_pins.insert(w.from_pin);
            connected_pins.insert(w.to_pin);
        }
        for node in &mut self.nodes {
            for pin in &mut node.inputs {
                pin.connected = connected_pins.contains(&pin.key);
            }
            for pin in &mut node.outputs {
                pin.connected = connected_pins.contains(&pin.key);
            }
        }
    }

    pub fn for_domain(domain: MockDomain) -> Self {
        match domain {
            MockDomain::BlueprintFlow => Self::wire_lab(),
            MockDomain::ShaderMaterial => Self::shader_material_scene(),
            MockDomain::GeometryNodes => Self::geometry_nodes_scene(),
        }
    }

    /// Domain 1: Blueprint-style Exec + Data + Reroute + Error diagnostic channel.
    pub fn wire_lab() -> Self {
        let mut g = Self::empty(1);
        g.comments.push(GraphCommentView {
            key: NodeKey(900),
            title: "Wire Lab · OBB sdSegment + Early-Z + Teardrop Orb".into(),
            rect: Rect::from_min_max(Vec2::new(-40.0, -50.0), Vec2::new(860.0, 440.0)),
            tint: Color32::from_rgba_unmultiplied(64, 130, 224, 42),
            selected: false,
        });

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
                make_pin(
                    11,
                    1,
                    PinDirection::Output,
                    "Exec",
                    "exec",
                    Color32::from_rgb(238, 244, 255),
                    PinShape::ExecArrow,
                    true,
                    false,
                ),
                make_pin(
                    12,
                    1,
                    PinDirection::Output,
                    "DeltaSec",
                    "float",
                    Color32::from_rgb(76, 209, 132),
                    PinShape::Circle,
                    true,
                    false,
                ),
                make_pin(
                    13,
                    1,
                    PinDirection::Output,
                    "Position",
                    "vec3",
                    Color32::from_rgb(245, 194, 66),
                    PinShape::Diamond,
                    true,
                    false,
                ),
            ],
        });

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
                make_pin(
                    21,
                    2,
                    PinDirection::Input,
                    "Exec",
                    "exec",
                    Color32::from_rgb(238, 244, 255),
                    PinShape::ExecArrow,
                    true,
                    false,
                ),
                make_pin(
                    22,
                    2,
                    PinDirection::Input,
                    "Delta 0.016",
                    "float",
                    Color32::from_rgb(76, 209, 132),
                    PinShape::Circle,
                    true,
                    true,
                ),
                make_pin(
                    23,
                    2,
                    PinDirection::Input,
                    "Origin",
                    "vec3",
                    Color32::from_rgb(245, 194, 66),
                    PinShape::Diamond,
                    true,
                    false,
                ),
            ],
            outputs: vec![
                make_pin(
                    24,
                    2,
                    PinDirection::Output,
                    "Next",
                    "exec",
                    Color32::from_rgb(238, 244, 255),
                    PinShape::ExecArrow,
                    true,
                    false,
                ),
                make_pin(
                    25,
                    2,
                    PinDirection::Output,
                    "Samples",
                    "stream",
                    Color32::from_rgb(92, 184, 255),
                    PinShape::Square,
                    true,
                    false,
                ),
                make_pin(
                    26,
                    2,
                    PinDirection::Output,
                    "Fault",
                    "error",
                    Color32::from_rgb(246, 68, 76),
                    PinShape::Circle,
                    true,
                    false,
                ),
            ],
        });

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
                make_pin(
                    31,
                    3,
                    PinDirection::Input,
                    "Exec",
                    "exec",
                    Color32::from_rgb(238, 244, 255),
                    PinShape::ExecArrow,
                    true,
                    false,
                ),
                make_pin(
                    32,
                    3,
                    PinDirection::Input,
                    "Stream",
                    "stream",
                    Color32::from_rgb(92, 184, 255),
                    PinShape::Square,
                    true,
                    false,
                ),
                make_pin(
                    33,
                    3,
                    PinDirection::Input,
                    "Diagnostic",
                    "error",
                    Color32::from_rgb(246, 68, 76),
                    PinShape::Circle,
                    true,
                    false,
                ),
            ],
            outputs: vec![],
        });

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
            inputs: vec![make_pin(
                41,
                4,
                PinDirection::Input,
                "Delta",
                "float",
                Color32::from_rgb(76, 209, 132),
                PinShape::Circle,
                true,
                true,
            )],
            outputs: vec![make_pin(
                42,
                4,
                PinDirection::Output,
                "Velocity",
                "vec3",
                Color32::from_rgb(245, 194, 66),
                PinShape::Diamond,
                false,
                false,
            )],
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
        g.rebuild_pulsing_index();

        g
    }

    /// Domain 2: PBR Shader Material Graph (TextureCoord -> Noise -> ColorRamp / NormalMap -> Principled BSDF -> Surface).
    pub fn shader_material_scene() -> Self {
        let mut g = Self::empty(2);
        let col_vec = Color32::from_rgb(122, 118, 242);
        let col_rgba = Color32::from_rgb(232, 198, 66);
        let col_float = Color32::from_rgb(168, 176, 190);
        let col_bsdf = Color32::from_rgb(84, 206, 122);

        g.comments.push(GraphCommentView {
            key: NodeKey(901),
            title: "PBR Procedural Wood Shader · Shader Graph Domain".into(),
            rect: Rect::from_min_max(Vec2::new(-30.0, -40.0), Vec2::new(980.0, 420.0)),
            tint: Color32::from_rgba_unmultiplied(198, 124, 52, 42),
            selected: false,
        });

        g.nodes.push(GraphNodeView {
            key: NodeKey(101),
            title: "Texture Coordinate".into(),
            subtitle: Some("Object UV".into()),
            category: "Input".into(),
            position: Vec2::new(10.0, 80.0),
            size: Vec2::new(185.0, 120.0),
            header_color: Color32::from_rgb(186, 72, 92),
            body_color: None,
            selected: false,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![],
            outputs: vec![
                make_pin(
                    1011,
                    101,
                    PinDirection::Output,
                    "UV",
                    "vec3",
                    col_vec,
                    PinShape::Circle,
                    true,
                    false,
                ),
                make_pin(
                    1012,
                    101,
                    PinDirection::Output,
                    "Normal",
                    "vec3",
                    col_vec,
                    PinShape::Circle,
                    false,
                    false,
                ),
            ],
        });

        g.nodes.push(GraphNodeView {
            key: NodeKey(102),
            title: "Noise Texture 3D".into(),
            subtitle: Some("fBm Octave".into()),
            category: "Texture".into(),
            position: Vec2::new(260.0, 50.0),
            size: Vec2::new(200.0, 155.0),
            header_color: Color32::from_rgb(206, 128, 48),
            body_color: None,
            selected: true,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![
                make_pin(
                    1021,
                    102,
                    PinDirection::Input,
                    "Vector",
                    "vec3",
                    col_vec,
                    PinShape::Circle,
                    true,
                    false,
                ),
                make_pin(
                    1022,
                    102,
                    PinDirection::Input,
                    "Scale 8.50",
                    "float",
                    col_float,
                    PinShape::Circle,
                    false,
                    true,
                ),
                make_pin(
                    1023,
                    102,
                    PinDirection::Input,
                    "Roughness 0.55",
                    "float",
                    col_float,
                    PinShape::Circle,
                    false,
                    true,
                ),
            ],
            outputs: vec![
                make_pin(
                    1024,
                    102,
                    PinDirection::Output,
                    "Fac",
                    "float",
                    col_float,
                    PinShape::Circle,
                    true,
                    false,
                ),
                make_pin(
                    1025,
                    102,
                    PinDirection::Output,
                    "Color",
                    "rgba",
                    col_rgba,
                    PinShape::Circle,
                    true,
                    false,
                ),
            ],
        });

        g.nodes.push(GraphNodeView {
            key: NodeKey(103),
            title: "Principled BSDF".into(),
            subtitle: Some("GGX Metallic".into()),
            category: "Shader".into(),
            position: Vec2::new(540.0, 40.0),
            size: Vec2::new(210.0, 185.0),
            header_color: Color32::from_rgb(54, 162, 104),
            body_color: None,
            selected: false,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![
                make_pin(
                    1031,
                    103,
                    PinDirection::Input,
                    "Base Color",
                    "rgba",
                    col_rgba,
                    PinShape::Circle,
                    true,
                    false,
                ),
                make_pin(
                    1032,
                    103,
                    PinDirection::Input,
                    "Roughness",
                    "float",
                    col_float,
                    PinShape::Circle,
                    true,
                    true,
                ),
                make_pin(
                    1033,
                    103,
                    PinDirection::Input,
                    "Coat 0.20",
                    "float",
                    col_float,
                    PinShape::Circle,
                    false,
                    true,
                ),
            ],
            outputs: vec![make_pin(
                1034,
                103,
                PinDirection::Output,
                "BSDF",
                "shader",
                col_bsdf,
                PinShape::Square,
                true,
                false,
            )],
        });

        g.nodes.push(GraphNodeView {
            key: NodeKey(104),
            title: "Material Output".into(),
            subtitle: Some("Surface Target".into()),
            category: "Output".into(),
            position: Vec2::new(800.0, 90.0),
            size: Vec2::new(160.0, 110.0),
            header_color: Color32::from_rgb(138, 62, 68),
            body_color: None,
            selected: false,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![make_pin(
                1041,
                104,
                PinDirection::Input,
                "Surface",
                "shader",
                col_bsdf,
                PinShape::Square,
                true,
                false,
            )],
            outputs: vec![],
        });

        g.wires = vec![
            GraphWireView {
                key: WireKey(101),
                from_pin: PinKey(1011),
                to_pin: PinKey(1021),
                from_node: NodeKey(101),
                to_node: NodeKey(102),
                kind: WireKind::Data,
                color: col_vec,
                selected: false,
                hovered: false,
                has_error: false,
                dimmed: false,
                pulse_u: Some(0.3),
                reroutes: vec![],
            },
            GraphWireView {
                key: WireKey(102),
                from_pin: PinKey(1025),
                to_pin: PinKey(1031),
                from_node: NodeKey(102),
                to_node: NodeKey(103),
                kind: WireKind::Data,
                color: col_rgba,
                selected: true,
                hovered: false,
                has_error: false,
                dimmed: false,
                pulse_u: Some(0.7),
                reroutes: vec![],
            },
            GraphWireView {
                key: WireKey(103),
                from_pin: PinKey(1024),
                to_pin: PinKey(1032),
                from_node: NodeKey(102),
                to_node: NodeKey(103),
                kind: WireKind::Data,
                color: col_float,
                selected: false,
                hovered: false,
                has_error: false,
                dimmed: false,
                pulse_u: None,
                reroutes: vec![],
            },
            GraphWireView {
                key: WireKey(104),
                from_pin: PinKey(1034),
                to_pin: PinKey(1041),
                from_node: NodeKey(103),
                to_node: NodeKey(104),
                kind: WireKind::Exec,
                color: col_bsdf,
                selected: false,
                hovered: false,
                has_error: false,
                dimmed: false,
                pulse_u: Some(0.5),
                reroutes: vec![],
            },
        ];
        g.rebuild_pulsing_index();

        g
    }

    /// Domain 3: Procedural Geometry Nodes (Grid -> Distribute Points -> Instance on Points -> Group Output).
    pub fn geometry_nodes_scene() -> Self {
        let mut g = Self::empty(3);
        let col_geo = Color32::from_rgb(56, 212, 168);
        let col_field = Color32::from_rgb(138, 178, 255);
        let col_inst = Color32::from_rgb(228, 140, 92);

        g.comments.push(GraphCommentView {
            key: NodeKey(902),
            title: "Procedural Scatter Pipeline · Geometry Nodes Domain".into(),
            rect: Rect::from_min_max(Vec2::new(-30.0, -40.0), Vec2::new(980.0, 420.0)),
            tint: Color32::from_rgba_unmultiplied(46, 178, 148, 42),
            selected: false,
        });

        g.nodes.push(GraphNodeView {
            key: NodeKey(201),
            title: "Grid Mesh".into(),
            subtitle: Some("256×256 Quad".into()),
            category: "Mesh".into(),
            position: Vec2::new(10.0, 60.0),
            size: Vec2::new(180.0, 125.0),
            header_color: Color32::from_rgb(44, 168, 134),
            body_color: None,
            selected: false,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![make_pin(
                2011,
                201,
                PinDirection::Input,
                "Size X 10.0",
                "float",
                col_field,
                PinShape::Diamond,
                false,
                true,
            )],
            outputs: vec![make_pin(
                2012,
                201,
                PinDirection::Output,
                "Mesh",
                "geometry",
                col_geo,
                PinShape::Square,
                true,
                false,
            )],
        });

        g.nodes.push(GraphNodeView {
            key: NodeKey(202),
            title: "Distribute Points".into(),
            subtitle: Some("Poisson Disk".into()),
            category: "Point".into(),
            position: Vec2::new(260.0, 40.0),
            size: Vec2::new(205.0, 150.0),
            header_color: Color32::from_rgb(66, 132, 212),
            body_color: None,
            selected: true,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![
                make_pin(
                    2021,
                    202,
                    PinDirection::Input,
                    "Mesh",
                    "geometry",
                    col_geo,
                    PinShape::Square,
                    true,
                    false,
                ),
                make_pin(
                    2022,
                    202,
                    PinDirection::Input,
                    "Density 12.0",
                    "float",
                    col_field,
                    PinShape::Diamond,
                    false,
                    true,
                ),
            ],
            outputs: vec![
                make_pin(
                    2023,
                    202,
                    PinDirection::Output,
                    "Points",
                    "geometry",
                    col_geo,
                    PinShape::Square,
                    true,
                    false,
                ),
                make_pin(
                    2024,
                    202,
                    PinDirection::Output,
                    "Rotation",
                    "field_vec3",
                    col_field,
                    PinShape::Diamond,
                    true,
                    false,
                ),
            ],
        });

        g.nodes.push(GraphNodeView {
            key: NodeKey(203),
            title: "Instance on Points".into(),
            subtitle: Some("GPU Instancing".into()),
            category: "Instances".into(),
            position: Vec2::new(540.0, 60.0),
            size: Vec2::new(210.0, 165.0),
            header_color: Color32::from_rgb(198, 114, 58),
            body_color: None,
            selected: false,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![
                make_pin(
                    2031,
                    203,
                    PinDirection::Input,
                    "Points",
                    "geometry",
                    col_geo,
                    PinShape::Square,
                    true,
                    false,
                ),
                make_pin(
                    2032,
                    203,
                    PinDirection::Input,
                    "Rotation",
                    "field_vec3",
                    col_field,
                    PinShape::Diamond,
                    true,
                    false,
                ),
            ],
            outputs: vec![make_pin(
                2033,
                203,
                PinDirection::Output,
                "Instances",
                "instances",
                col_inst,
                PinShape::Square,
                true,
                false,
            )],
        });

        g.nodes.push(GraphNodeView {
            key: NodeKey(204),
            title: "Group Output".into(),
            subtitle: Some("Scene Mesh".into()),
            category: "Output".into(),
            position: Vec2::new(810.0, 90.0),
            size: Vec2::new(155.0, 110.0),
            header_color: Color32::from_rgb(112, 82, 198),
            body_color: None,
            selected: false,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![make_pin(
                2041,
                204,
                PinDirection::Input,
                "Geometry",
                "instances",
                col_inst,
                PinShape::Square,
                true,
                false,
            )],
            outputs: vec![],
        });

        g.wires = vec![
            GraphWireView {
                key: WireKey(201),
                from_pin: PinKey(2012),
                to_pin: PinKey(2021),
                from_node: NodeKey(201),
                to_node: NodeKey(202),
                kind: WireKind::Exec,
                color: col_geo,
                selected: false,
                hovered: false,
                has_error: false,
                dimmed: false,
                pulse_u: Some(0.2),
                reroutes: vec![],
            },
            GraphWireView {
                key: WireKey(202),
                from_pin: PinKey(2023),
                to_pin: PinKey(2031),
                from_node: NodeKey(202),
                to_node: NodeKey(203),
                kind: WireKind::Exec,
                color: col_geo,
                selected: true,
                hovered: false,
                has_error: false,
                dimmed: false,
                pulse_u: Some(0.65),
                reroutes: vec![],
            },
            GraphWireView {
                key: WireKey(203),
                from_pin: PinKey(2024),
                to_pin: PinKey(2032),
                from_node: NodeKey(202),
                to_node: NodeKey(203),
                kind: WireKind::Field,
                color: col_field,
                selected: false,
                hovered: false,
                has_error: false,
                dimmed: false,
                pulse_u: None,
                reroutes: vec![],
            },
            GraphWireView {
                key: WireKey(204),
                from_pin: PinKey(2033),
                to_pin: PinKey(2041),
                from_node: NodeKey(203),
                to_node: NodeKey(204),
                kind: WireKind::Exec,
                color: col_inst,
                selected: false,
                hovered: false,
                has_error: false,
                dimmed: false,
                pulse_u: Some(0.85),
                reroutes: vec![],
            },
        ];
        g.rebuild_pulsing_index();

        g
    }

    /// Generates a deterministic layered stress-test graph with exact `target_wires` wires
    /// (`200`, `1000`, or `5000`) to benchmark Draw Calls, Segments, Culling, Overdraw, and `k/N` uploads.
    pub fn stress_benchmark(target_wires: usize) -> Self {
        let target_wires = target_wires.max(10);
        let node_count = ((target_wires as f32 / 2.5).ceil() as usize).max(12);
        Self::build_lattice_stress(node_count, target_wires, 10_000 + target_wires as u64)
    }

    /// Generates a deterministic node-count stress-test graph (`200`, `500`, `1_000`, `2_000`,
    /// `5_000`, or `10_000` nodes) with configurable wire density multiplier (`wires_per_node`).
    pub fn stress_benchmark_nodes(node_count: usize, wires_per_node: f32) -> Self {
        let node_count = node_count.max(12);
        let density = wires_per_node.clamp(0.5, 4.0);
        let target_wires = ((node_count as f32 * density).round() as usize).max(node_count);
        Self::build_lattice_stress(node_count, target_wires, 50_000 + node_count as u64)
    }

    fn build_lattice_stress(node_count: usize, target_wires: usize, graph_id: u64) -> Self {
        let mut g = Self::empty(graph_id);
        let cols = ((node_count as f32).sqrt().ceil() as usize).max(4);
        let palette = [
            Color32::from_rgb(92, 184, 255),
            Color32::from_rgb(76, 209, 132),
            Color32::from_rgb(245, 194, 66),
            Color32::from_rgb(218, 122, 246),
            Color32::from_rgb(238, 244, 255),
        ];

        g.nodes.reserve(node_count);
        for i in 0..node_count {
            let col = i % cols;
            let row = i / cols;
            let n_id = (i + 1) as u64;
            let base_pin = n_id * 10;
            let color = palette[i % palette.len()];
            g.nodes.push(GraphNodeView {
                key: NodeKey(n_id),
                title: format!("Node #{n_id}"),
                subtitle: None,
                category: "Stress".into(),
                position: Vec2::new(col as f32 * 290.0, row as f32 * 155.0),
                size: Vec2::new(180.0, 115.0),
                header_color: color,
                body_color: None,
                selected: i == 0,
                dimmed: false,
                has_error: i % 97 == 13,
                is_reroute: false,
                inputs: vec![
                    make_pin(
                        base_pin + 1,
                        n_id,
                        PinDirection::Input,
                        "In A",
                        "data",
                        color,
                        PinShape::Circle,
                        true,
                        false,
                    ),
                    make_pin(
                        base_pin + 2,
                        n_id,
                        PinDirection::Input,
                        "In B",
                        "float",
                        palette[(i + 1) % palette.len()],
                        PinShape::Diamond,
                        true,
                        true,
                    ),
                ],
                outputs: vec![
                    make_pin(
                        base_pin + 3,
                        n_id,
                        PinDirection::Output,
                        "Out A",
                        "data",
                        color,
                        PinShape::Circle,
                        true,
                        false,
                    ),
                    make_pin(
                        base_pin + 4,
                        n_id,
                        PinDirection::Output,
                        "Out B",
                        "float",
                        palette[(i + 1) % palette.len()],
                        PinShape::Diamond,
                        true,
                        false,
                    ),
                ],
            });
        }

        let mut w_id = 1u64;
        g.wires.reserve(target_wires);
        for i in 0..node_count {
            if g.wires.len() >= target_wires {
                break;
            }
            let from_n = (i + 1) as u64;
            let targets = [i + 1, i + cols, i + cols + 1, i + 2];
            for (slot, &t_idx) in targets.iter().enumerate() {
                if g.wires.len() >= target_wires || t_idx >= node_count {
                    break;
                }
                let to_n = (t_idx + 1) as u64;
                let out_pin = from_n * 10 + if slot % 2 == 0 { 3 } else { 4 };
                let in_pin = to_n * 10 + if slot % 2 == 0 { 1 } else { 2 };
                let color = palette[(i + slot) % palette.len()];
                g.wires.push(GraphWireView {
                    key: WireKey(w_id),
                    from_pin: PinKey(out_pin),
                    to_pin: PinKey(in_pin),
                    from_node: NodeKey(from_n),
                    to_node: NodeKey(to_n),
                    kind: if slot == 0 && i % 5 == 0 {
                        WireKind::Exec
                    } else {
                        WireKind::Data
                    },
                    color,
                    selected: w_id == 1,
                    hovered: false,
                    has_error: w_id % 120 == 7,
                    dimmed: false,
                    // ~5% of wires carry live pulse orbs to exercise decoupled orb wide-quads.
                    pulse_u: if w_id % 20 == 0 {
                        Some(((w_id * 37) % 100) as f32 / 100.0)
                    } else {
                        None
                    },
                    reroutes: Vec::new(),
                });
                w_id += 1;
            }
        }
        g.rebuild_pulsing_index();

        g
    }

    /// Creates a new domain-neutral mock node at `world_pos` and optionally connects `source_pin`.
    pub fn spawn_node_and_connect(
        &mut self,
        title: &str,
        category: &str,
        header_color: Color32,
        world_pos: Vec2,
        source_pin: Option<PinKey>,
    ) -> NodeKey {
        let next_n = self.nodes.iter().map(|n| n.key.0).max().unwrap_or(1000) + 1;
        let base_pin = next_n * 100;
        let src_info = source_pin.and_then(|pk| self.find_pin(pk).cloned());
        let (pin_tag, pin_col, pin_shape) = src_info
            .as_ref()
            .map(|p| (p.type_tag.as_str(), p.color, p.shape))
            .unwrap_or(("float", Color32::from_rgb(76, 209, 132), PinShape::Circle));

        let in_key = PinKey(base_pin + 1);
        let out_key = PinKey(base_pin + 2);
        self.nodes.push(GraphNodeView {
            key: NodeKey(next_n),
            title: title.into(),
            subtitle: Some(category.into()),
            category: category.into(),
            position: world_pos,
            size: Vec2::new(190.0, 118.0),
            header_color,
            body_color: None,
            selected: true,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![make_pin(
                in_key.0,
                next_n,
                PinDirection::Input,
                "In",
                pin_tag,
                pin_col,
                pin_shape,
                src_info
                    .as_ref()
                    .is_some_and(|p| p.direction == PinDirection::Output),
                true,
            )],
            outputs: vec![make_pin(
                out_key.0,
                next_n,
                PinDirection::Output,
                "Out",
                pin_tag,
                pin_col,
                pin_shape,
                src_info
                    .as_ref()
                    .is_some_and(|p| p.direction == PinDirection::Input),
                false,
            )],
        });

        if let Some(src) = src_info {
            let (from, to) = if src.direction == PinDirection::Output {
                (src.key, in_key)
            } else {
                (out_key, src.key)
            };
            self.on_command(GraphCommand::ConnectPins { from, to });
        } else {
            self.revision += 1;
        }
        NodeKey(next_n)
    }

    /// Spawns a large multi-pin node (`360×280`, 6 inputs + 6 outputs) for outline, click, and marquee testing.
    pub fn spawn_large_node(&mut self, world_pos: Vec2) -> NodeKey {
        let next_n = self.nodes.iter().map(|n| n.key.0).max().unwrap_or(1000) + 1;
        let base_pin = next_n * 100;
        let pin_specs: [(&str, &str, Color32, PinShape, bool); 6] = [
            (
                "Exec",
                "exec",
                Color32::from_rgb(238, 244, 255),
                PinShape::ExecArrow,
                false,
            ),
            (
                "Weight",
                "float",
                Color32::from_rgb(76, 209, 132),
                PinShape::Circle,
                true,
            ),
            (
                "Position",
                "vec3",
                Color32::from_rgb(245, 194, 66),
                PinShape::Diamond,
                false,
            ),
            (
                "Stream",
                "stream",
                Color32::from_rgb(92, 184, 255),
                PinShape::Square,
                false,
            ),
            (
                "Albedo",
                "rgba",
                Color32::from_rgb(232, 198, 66),
                PinShape::Circle,
                false,
            ),
            (
                "Fault",
                "error",
                Color32::from_rgb(246, 68, 76),
                PinShape::Circle,
                false,
            ),
        ];

        let inputs = pin_specs
            .iter()
            .enumerate()
            .map(|(i, (lbl, tag, col, shape, slot))| {
                make_pin(
                    base_pin + 1 + i as u64,
                    next_n,
                    PinDirection::Input,
                    lbl,
                    tag,
                    *col,
                    *shape,
                    false,
                    *slot,
                )
            })
            .collect();
        let outputs = pin_specs
            .iter()
            .enumerate()
            .map(|(i, (lbl, tag, col, shape, _))| {
                make_pin(
                    base_pin + 21 + i as u64,
                    next_n,
                    PinDirection::Output,
                    lbl,
                    tag,
                    *col,
                    *shape,
                    false,
                    false,
                )
            })
            .collect();

        for n in &mut self.nodes {
            n.selected = false;
        }
        self.nodes.push(GraphNodeView {
            key: NodeKey(next_n),
            title: format!("Large Master Node #{next_n}"),
            subtitle: Some("360×280 · 12 Pins".into()),
            category: "Large".into(),
            position: world_pos,
            size: Vec2::new(360.0, 280.0),
            header_color: Color32::from_rgb(214, 118, 36),
            body_color: None,
            selected: true,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs,
            outputs,
        });
        self.revision += 1;
        NodeKey(next_n)
    }

    /// Spawns a compatible/incompatible Pin pair spaced ~260px apart for PinField attraction/repulsion testing.
    pub fn spawn_pin_field_test_pair(&mut self, origin: Vec2) -> (NodeKey, NodeKey) {
        let left_id = self.nodes.iter().map(|n| n.key.0).max().unwrap_or(1000) + 1;
        let right_id = left_id + 1;
        let lb = left_id * 100;
        let rb = right_id * 100;

        self.nodes.push(GraphNodeView {
            key: NodeKey(left_id),
            title: "PinField Source".into(),
            subtitle: Some("拖出引脚测试磁吸/排斥".into()),
            category: "PinTest".into(),
            position: origin,
            size: Vec2::new(205.0, 175.0),
            header_color: Color32::from_rgb(56, 146, 224),
            body_color: None,
            selected: false,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![],
            outputs: vec![
                make_pin(
                    lb + 1,
                    left_id,
                    PinDirection::Output,
                    "Exec",
                    "exec",
                    Color32::from_rgb(238, 244, 255),
                    PinShape::ExecArrow,
                    false,
                    false,
                ),
                make_pin(
                    lb + 2,
                    left_id,
                    PinDirection::Output,
                    "Float",
                    "float",
                    Color32::from_rgb(76, 209, 132),
                    PinShape::Circle,
                    false,
                    false,
                ),
                make_pin(
                    lb + 3,
                    left_id,
                    PinDirection::Output,
                    "Vec3",
                    "vec3",
                    Color32::from_rgb(245, 194, 66),
                    PinShape::Diamond,
                    false,
                    false,
                ),
                make_pin(
                    lb + 4,
                    left_id,
                    PinDirection::Output,
                    "Error",
                    "error",
                    Color32::from_rgb(246, 68, 76),
                    PinShape::Circle,
                    false,
                    false,
                ),
            ],
        });

        self.nodes.push(GraphNodeView {
            key: NodeKey(right_id),
            title: "PinField Target".into(),
            subtitle: Some("兼容相吸 · 异类排斥".into()),
            category: "PinTest".into(),
            position: origin + Vec2::new(270.0, 12.0),
            size: Vec2::new(210.0, 175.0),
            header_color: Color32::from_rgb(46, 178, 140),
            body_color: None,
            selected: false,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![
                make_pin(
                    rb + 1,
                    right_id,
                    PinDirection::Input,
                    "Exec (吸)",
                    "exec",
                    Color32::from_rgb(238, 244, 255),
                    PinShape::ExecArrow,
                    false,
                    false,
                ),
                make_pin(
                    rb + 2,
                    right_id,
                    PinDirection::Input,
                    "Float (吸)",
                    "float",
                    Color32::from_rgb(76, 209, 132),
                    PinShape::Circle,
                    false,
                    false,
                ),
                make_pin(
                    rb + 3,
                    right_id,
                    PinDirection::Input,
                    "Stream (斥)",
                    "stream",
                    Color32::from_rgb(92, 184, 255),
                    PinShape::Square,
                    false,
                    false,
                ),
                make_pin(
                    rb + 4,
                    right_id,
                    PinDirection::Input,
                    "RGBA (斥)",
                    "rgba",
                    Color32::from_rgb(232, 198, 66),
                    PinShape::Circle,
                    false,
                    false,
                ),
            ],
            outputs: vec![],
        });
        self.revision += 1;
        (NodeKey(left_id), NodeKey(right_id))
    }

    /// Spawns a multi-size node cluster (1 large + 2 medium + 1 compact) with a rerouted wire for selection & reroute testing.
    pub fn spawn_multi_size_cluster(&mut self, origin: Vec2) -> Vec<NodeKey> {
        let large = self.spawn_large_node(origin);
        let med_a = self.spawn_node_and_connect(
            "Medium Node A",
            "Cluster",
            Color32::from_rgb(56, 146, 224),
            origin + Vec2::new(420.0, 10.0),
            None,
        );
        let med_b = self.spawn_node_and_connect(
            "Medium Node B",
            "Cluster",
            Color32::from_rgb(138, 92, 232),
            origin + Vec2::new(420.0, 165.0),
            None,
        );
        let small = self.spawn_node_and_connect(
            "Compact",
            "Mini",
            Color32::from_rgb(46, 178, 140),
            origin + Vec2::new(660.0, 88.0),
            None,
        );
        if let Some(n) = self.nodes.iter_mut().find(|n| n.key == small) {
            n.size = Vec2::new(145.0, 96.0);
        }

        // Connect large -> med_a and add an initial draggable Reroute point.
        let from_pin = self
            .nodes
            .iter()
            .find(|n| n.key == large)
            .and_then(|n| n.outputs.get(1))
            .map(|p| p.key);
        let to_pin = self
            .nodes
            .iter()
            .find(|n| n.key == med_a)
            .and_then(|n| n.inputs.first())
            .map(|p| p.key);
        if let (Some(from), Some(to)) = (from_pin, to_pin) {
            self.on_command(GraphCommand::ConnectPins { from, to });
            if let Some(w) = self.wires.last_mut() {
                let id = self.next_reroute_id;
                self.next_reroute_id += 1;
                w.reroutes.push(RerouteAnchor {
                    key: RerouteKey(id),
                    position: origin + Vec2::new(390.0, 72.0),
                });
            }
        }
        self.revision += 1;
        vec![large, med_a, med_b, small]
    }

    /// Inserts a draggable Reroute anchor at the midpoint of `preferred_wire` (or first wire).
    pub fn insert_reroute_on_wire_midpoint(
        &mut self,
        preferred_wire: Option<WireKey>,
    ) -> Option<(WireKey, RerouteKey)> {
        let pin_pos = self.compute_pin_positions();
        let target_idx = preferred_wire
            .and_then(|wk| self.wires.iter().position(|w| w.key == wk))
            .or_else(|| self.wires.iter().position(|w| w.selected))
            .or_else(|| (!self.wires.is_empty()).then_some(0))?;
        let wire = self.wires.get(target_idx)?;
        let a = pin_pos.get(&wire.from_pin).copied()?;
        let b = pin_pos.get(&wire.to_pin).copied()?;
        let seg_idx = wire.reroutes.len();
        let prev_pt = wire.reroutes.last().map(|r| r.position).unwrap_or(a);
        let mid = (prev_pt + b) * 0.5 + Vec2::new(0.0, if seg_idx % 2 == 0 { -22.0 } else { 22.0 });
        let wire_key = wire.key;
        let expected_id = RerouteKey(self.next_reroute_id);
        self.on_command(GraphCommand::InsertReroute {
            wire: wire_key,
            segment_index: seg_idx,
            world_pos: mid,
        });
        Some((wire_key, expected_id))
    }

    /// Removes a specific Reroute anchor from a wire.
    pub fn remove_reroute(&mut self, wire: WireKey, reroute: RerouteKey) -> bool {
        if let Some(w) = self.wires.iter_mut().find(|w| w.key == wire) {
            let before = w.reroutes.len();
            w.reroutes.retain(|r| r.key != reroute);
            if w.reroutes.len() != before {
                self.revision += 1;
                return true;
            }
        }
        false
    }

    /// Toggles dimmed state on unselected nodes and wires for state contrast testing.
    pub fn set_dim_unselected(&mut self, enabled: bool) {
        let any_selected =
            self.nodes.iter().any(|n| n.selected) || self.wires.iter().any(|w| w.selected);
        let dim_active = enabled && any_selected;
        let mut changed = false;
        for n in &mut self.nodes {
            let next = dim_active && !n.selected;
            if n.dimmed != next {
                n.dimmed = next;
                changed = true;
            }
        }
        for w in &mut self.wires {
            let next = dim_active && !w.selected && !w.has_error;
            if w.dimmed != next {
                w.dimmed = next;
                changed = true;
            }
        }
        if changed {
            self.revision += 1;
        }
    }

    /// Computes canonical world-space pin positions for all nodes (at `zoom = 1.0`).
    pub fn compute_pin_positions(&self) -> HashMap<PinKey, Vec2> {
        let mut map = HashMap::with_capacity(self.nodes.len() * 4);
        for node in &self.nodes {
            let header_h = 34.0;
            let row_gap = 26.0;
            for (idx, pin) in node.inputs.iter().enumerate() {
                let pos = pin
                    .local_offset
                    .map(|o| node.position + o)
                    .unwrap_or_else(|| {
                        Vec2::new(
                            node.position.x + 8.0,
                            node.position.y + header_h + 18.0 + idx as f32 * row_gap,
                        )
                    });
                map.insert(pin.key, pos);
            }
            for (idx, pin) in node.outputs.iter().enumerate() {
                let pos = pin
                    .local_offset
                    .map(|o| node.position + o)
                    .unwrap_or_else(|| {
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

    /// Computes world-space bounding box of all nodes and comments (cached per `revision`).
    pub fn content_bounds(&mut self) -> Option<Rect> {
        if self.cached_bounds_revision == self.revision {
            return self.cached_content_bounds;
        }
        let bounds = if self.nodes.is_empty() && self.comments.is_empty() {
            None
        } else {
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
        };
        self.cached_content_bounds = bounds;
        self.cached_bounds_revision = self.revision;
        bounds
    }

    /// Updates hovered wire flag in `O(1)` when unchanged (or touches only previous/next wire)
    /// and bumps `revision` only on actual visual change.
    pub fn set_wire_hovered(&mut self, prev: Option<WireKey>, next: Option<WireKey>) -> bool {
        if prev == next {
            return false;
        }
        if let Some(pk) = prev
            && let Some(w) = self.wires.iter_mut().find(|w| w.key == pk)
        {
            w.hovered = false;
        }
        if let Some(nk) = next
            && let Some(w) = self.wires.iter_mut().find(|w| w.key == nk)
        {
            w.hovered = true;
        }
        self.revision += 1;
        true
    }

    /// Advances animated pulse orbs at uniform normalized arc-length speed (touches ONLY pulsing wires).
    pub fn advance_pulses(&mut self, dt: f32, speed_scale: f32) {
        let step = dt * 0.42 * speed_scale.clamp(0.0, 4.0);
        if step <= 0.0 {
            return;
        }
        for &i in &self.pulsing_wire_indices {
            if let Some(wire) = self.wires.get_mut(i)
                && let Some(u) = wire.pulse_u.as_mut()
            {
                let speed = 0.85 + (i % 3) as f32 * 0.15;
                *u = (*u + step * speed) % 1.0;
            }
        }
    }

    /// Toggles error highlight on wire #6 (or first wire in other scenes).
    pub fn toggle_error_demo(&mut self) {
        let idx = self
            .wires
            .iter()
            .position(|w| w.key == WireKey(6))
            .or_else(|| (!self.wires.is_empty()).then_some(0));
        if let Some(i) = idx {
            self.wires[i].has_error = !self.wires[i].has_error;
            self.revision += 1;
        }
    }

    fn find_pin(&self, key: PinKey) -> Option<&GraphPinView> {
        for n in &self.nodes {
            if let Some(p) = n
                .inputs
                .iter()
                .chain(n.outputs.iter())
                .find(|p| p.key == key)
            {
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
                if moves.len() <= 8 {
                    for (key, pos) in moves {
                        if let Some(n) = self.nodes.iter_mut().find(|n| n.key == key) {
                            n.position = pos;
                        }
                    }
                } else {
                    // 批量移动改用 HashMap 索引，避免 5000 节点全选拖拽出现 O(N²) 线性扫描。
                    let move_map: HashMap<NodeKey, Vec2> = moves.into_iter().collect();
                    for n in &mut self.nodes {
                        if let Some(&pos) = move_map.get(&n.key) {
                            n.position = pos;
                        }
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
                if !self.can_connect(from, to).is_allowed() {
                    return;
                }
                if let (Some(a), Some(b)) =
                    (self.find_pin(from).cloned(), self.find_pin(to).cloned())
                {
                    // 统一归一化连线方向为 Output -> Input，避免反向拖线产生倒置边。
                    let (src, dst) = if a.direction == PinDirection::Output {
                        (a, b)
                    } else {
                        (b, a)
                    };
                    let id = self.next_wire_id;
                    self.next_wire_id += 1;
                    let new_idx = self.wires.len();
                    self.wires.push(GraphWireView {
                        key: WireKey(id),
                        from_pin: src.key,
                        to_pin: dst.key,
                        from_node: src.node,
                        to_node: dst.node,
                        kind: if src.type_tag == "exec" {
                            WireKind::Exec
                        } else {
                            WireKind::Data
                        },
                        color: src.color,
                        selected: false,
                        hovered: false,
                        has_error: false,
                        dimmed: false,
                        pulse_u: Some(0.0),
                        reroutes: Vec::new(),
                    });
                    self.pulsing_wire_indices.push(new_idx);
                    self.refresh_pin_connected_flags();
                    self.revision += 1;
                }
            }
            GraphCommand::DisconnectWire(wire) => {
                self.wires.retain(|w| w.key != wire);
                self.rebuild_pulsing_index();
                self.refresh_pin_connected_flags();
                self.revision += 1;
            }
            GraphCommand::DeleteSelection { nodes, wires } => {
                // 使用 HashSet 避免批量删除退化为 O(N² + E²)。
                let node_set: HashSet<NodeKey> = nodes.into_iter().collect();
                let wire_set: HashSet<WireKey> = wires.into_iter().collect();
                self.wires.retain(|w| {
                    !wire_set.contains(&w.key)
                        && !node_set.contains(&w.from_node)
                        && !node_set.contains(&w.to_node)
                });
                self.nodes.retain(|n| !node_set.contains(&n.key));
                self.rebuild_pulsing_index();
                self.refresh_pin_connected_flags();
                self.revision += 1;
            }
            GraphCommand::Select { nodes, wires } => {
                let node_set: HashSet<NodeKey> = nodes.into_iter().collect();
                let wire_set: HashSet<WireKey> = wires.into_iter().collect();
                let mut changed = false;
                for n in &mut self.nodes {
                    let sel = node_set.contains(&n.key);
                    if n.selected != sel {
                        n.selected = sel;
                        changed = true;
                    }
                }
                for w in &mut self.wires {
                    let sel = wire_set.contains(&w.key);
                    if w.selected != sel {
                        w.selected = sel;
                        changed = true;
                    }
                }
                if changed {
                    self.revision += 1;
                }
            }
            GraphCommand::OpenContextMenu { .. } | GraphCommand::Undo | GraphCommand::Redo => {}
        }
    }
}
