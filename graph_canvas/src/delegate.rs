//! Host delegate & embedded slot widget builder traits for `graph_canvas`.

use math::{Rect, Vec2};

use crate::model::{NodeKey, PinKey, RerouteKey, WireKey};

/// Result returned by [`GraphHostDelegate::can_connect`] to guide snap feedback & connection admission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectDecision {
    /// Connection is valid directly.
    Allow,
    /// Connection is valid with an implicit host conversion (displays hint label).
    AllowWithConversion { label: String },
    /// Connection is rejected with an explanatory reason shown in the hover bubble.
    Reject { reason: String },
}

impl ConnectDecision {
    #[inline]
    pub fn is_allowed(&self) -> bool {
        matches!(self, Self::Allow | Self::AllowWithConversion { .. })
    }
}

/// Semantic edit commands emitted by `graph_canvas` (confirmed once on release, zero per-frame spam).
#[derive(Clone, Debug, PartialEq)]
pub enum GraphCommand {
    /// Commit new positions for one or more dragged nodes.
    MoveNodes(Vec<(NodeKey, Vec2)>),
    /// Connect two pins.
    ConnectPins { from: PinKey, to: PinKey },
    /// Disconnect an existing wire.
    DisconnectWire(WireKey),
    /// Delete the selected nodes and/or wires.
    DeleteSelection {
        nodes: Vec<NodeKey>,
        wires: Vec<WireKey>,
    },
    /// Insert a reroute anchor along an existing wire (e.g. double-click wire).
    InsertReroute {
        wire: WireKey,
        segment_index: usize,
        world_pos: Vec2,
    },
    /// Move an existing reroute anchor.
    MoveReroute {
        wire: WireKey,
        reroute: RerouteKey,
        world_pos: Vec2,
    },
    /// Update current selection set.
    Select {
        nodes: Vec<NodeKey>,
        wires: Vec<WireKey>,
    },
    /// Request host context menu at canvas world & screen coordinates.
    OpenContextMenu {
        screen_pos: Vec2,
        world_pos: Vec2,
        hit_node: Option<NodeKey>,
        hit_wire: Option<WireKey>,
    },
    /// Forward Undo request to host transaction authority.
    Undo,
    /// Forward Redo request to host transaction authority.
    Redo,
}

/// Host delegate implementing domain-specific validation and command execution.
pub trait GraphHostDelegate {
    /// Validates whether connecting `from` to `to` is allowed in the host domain.
    fn can_connect(&self, from: PinKey, to: PinKey) -> ConnectDecision;

    /// Receives confirmed semantic commands from `graph_canvas`.
    fn on_command(&mut self, command: GraphCommand);
}

/// Layout context passed to [`SlotWidgetBuilder`] when mounting embedded EUI controls inside a node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlotWidgetContext {
    pub node: NodeKey,
    pub pin: Option<PinKey>,
    pub screen_rect: Rect,
    pub zoom: f32,
}

/// Host-supplied builder for injecting inline EUI widgets into node slots when LOD allows (`zoom >= 0.45`).
pub trait SlotWidgetBuilder {
    /// Returns whether this node/pin needs an inline EUI widget mounted.
    fn has_slot_widget(&self, node: NodeKey, pin: Option<PinKey>) -> bool;

    /// Mounts or updates the inline EUI widget inside the given screen rect.
    fn mount_slot_widget(&mut self, ctx: SlotWidgetContext);
}

/// No-op slot widget builder for hosts without embedded inline widgets.
#[derive(Clone, Copy, Debug, Default)]
pub struct NullSlotWidgetBuilder;

impl SlotWidgetBuilder for NullSlotWidgetBuilder {
    fn has_slot_widget(&self, _node: NodeKey, _pin: Option<PinKey>) -> bool {
        false
    }

    fn mount_slot_widget(&mut self, _ctx: SlotWidgetContext) {}
}
