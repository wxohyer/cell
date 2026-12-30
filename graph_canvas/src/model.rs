//! Opaque domain-agnostic graph identities and read-only view models.

use math::{Color32, Rect, Vec2};
use serde::{Deserialize, Serialize};

/// Opaque graph identity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct GraphId(pub u64);

/// Opaque node identity (never tied to `blueprint_editor::NodeId`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NodeKey(pub u64);

/// Opaque pin identity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PinKey(pub u64);

/// Opaque wire identity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WireKey(pub u64);

/// Opaque reroute anchor identity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RerouteKey(pub u64);

/// Pin signal direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PinDirection {
    Input,
    Output,
}

/// Visual pin glyph shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PinShape {
    #[default]
    Circle,
    ExecArrow,
    Diamond,
    Square,
    HollowRing,
    RerouteDot,
}

impl PinShape {
    #[inline]
    pub const fn to_gpu_shape_kind(self) -> u32 {
        match self {
            Self::Circle => cell_graphics::PIN_SHAPE_CIRCLE,
            Self::ExecArrow => cell_graphics::PIN_SHAPE_EXEC_ARROW,
            Self::Diamond => cell_graphics::PIN_SHAPE_DIAMOND,
            Self::Square => cell_graphics::PIN_SHAPE_SQUARE,
            Self::HollowRing => cell_graphics::PIN_SHAPE_HOLLOW_RING,
            Self::RerouteDot => cell_graphics::PIN_SHAPE_REROUTE_DOT,
        }
    }
}

/// Semantic wire channel category (domain-neutral: execution/control vs typed data).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WireKind {
    #[default]
    Data,
    Exec,
    Field,
}

/// Diagnostic severity for generic graph badges & error wire highlighting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiagnosticSeverity {
    #[default]
    Info,
    Warning,
    Error,
}

/// Generic diagnostic badge attachable to a node, pin, or wire (e.g. `frame.pc` error highlight).
#[derive(Clone, Debug, PartialEq)]
pub struct GraphDiagnosticBadge {
    pub severity: DiagnosticSeverity,
    pub node: Option<NodeKey>,
    pub pin: Option<PinKey>,
    pub wire: Option<WireKey>,
    pub label: String,
    pub detail: String,
    pub color: Option<Color32>,
}

impl GraphDiagnosticBadge {
    pub fn error_on_node(node: NodeKey, label: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            severity: DiagnosticSeverity::Error,
            node: Some(node),
            pin: None,
            wire: None,
            label: label.into(),
            detail: detail.into(),
            color: Some(Color32::from_rgb(244, 67, 74)),
        }
    }

    pub fn error_on_wire(wire: WireKey, label: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            severity: DiagnosticSeverity::Error,
            node: None,
            pin: None,
            wire: Some(wire),
            label: label.into(),
            detail: detail.into(),
            color: Some(Color32::from_rgb(244, 67, 74)),
        }
    }
}

mod vec2_serde {
    use math::Vec2;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(v: &Vec2, s: S) -> Result<S::Ok, S::Error> {
        [v.x, v.y].serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec2, D::Error> {
        let [x, y] = <[f32; 2]>::deserialize(d)?;
        Ok(Vec2::new(x, y))
    }
}

/// Reroute waypoint placed along a wire.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RerouteAnchor {
    pub key: RerouteKey,
    #[serde(with = "vec2_serde")]
    pub position: Vec2,
}

/// Read-only projection of a single pin on a node.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphPinView {
    pub key: PinKey,
    pub node: NodeKey,
    pub direction: PinDirection,
    pub label: String,
    pub type_tag: String,
    pub color: Color32,
    pub shape: PinShape,
    pub connected: bool,
    pub has_inline_slot: bool,
    /// Optional local anchor override relative to node top-left at `zoom = 1.0`.
    pub local_offset: Option<Vec2>,
}

/// Read-only projection of a single node.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphNodeView {
    pub key: NodeKey,
    pub title: String,
    pub subtitle: Option<String>,
    pub category: String,
    /// Top-left position in canvas world space (`zoom = 1.0`).
    pub position: Vec2,
    /// Nominal size at `zoom = 1.0` (width, height).
    pub size: Vec2,
    pub header_color: Color32,
    pub body_color: Option<Color32>,
    pub selected: bool,
    pub dimmed: bool,
    pub has_error: bool,
    pub is_reroute: bool,
    pub inputs: Vec<GraphPinView>,
    pub outputs: Vec<GraphPinView>,
}

impl GraphNodeView {
    #[inline]
    pub fn world_rect(&self) -> Rect {
        Rect::from_min_max(self.position, self.position + self.size)
    }
}

/// Read-only projection of a Comment / Group backdrop frame.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphCommentView {
    pub key: NodeKey,
    pub title: String,
    pub rect: Rect,
    pub tint: Color32,
    pub selected: bool,
}

/// Read-only projection of a single wire connecting two pins.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphWireView {
    pub key: WireKey,
    pub from_pin: PinKey,
    pub to_pin: PinKey,
    pub from_node: NodeKey,
    pub to_node: NodeKey,
    pub kind: WireKind,
    pub color: Color32,
    pub selected: bool,
    pub hovered: bool,
    pub has_error: bool,
    pub dimmed: bool,
    /// Optional pulse animation phase `u ∈ [0.0, 1.0]` (`None` disables orb).
    pub pulse_u: Option<f32>,
    /// Intermediate reroute anchors along this wire in world space.
    pub reroutes: Vec<RerouteAnchor>,
}

/// Read-only host view model consumed by `graph_canvas` (single source of truth stays in host).
pub trait GraphViewModel {
    fn graph_id(&self) -> GraphId;
    fn revision(&self) -> u64;
    fn nodes(&self) -> &[GraphNodeView];
    fn wires(&self) -> &[GraphWireView];
    fn comments(&self) -> &[GraphCommentView] {
        &[]
    }
    fn diagnostics(&self) -> &[GraphDiagnosticBadge] {
        &[]
    }
}
