//! Domain-agnostic node-graph canvas kernel (`graph_canvas`).
//!
//! Strictly layered above `math` / `cell_graphics` / `eui_font` / `eui` / `render`,
//! with zero dependencies on `blueprint*`, `db`, `cell_project`, or any VM/Wasm runtime.
//! Hosts (Blueprint, Shader Graph, Geometry Nodes, etc.) bind via [`GraphViewModel`],
//! [`GraphHostDelegate`], [`SlotWidgetBuilder`], and [`GraphDiagnosticBadge`].

pub mod delegate;
pub mod model;
pub mod tokens;

pub use delegate::{
    ConnectDecision, GraphCommand, GraphHostDelegate, SlotWidgetBuilder, SlotWidgetContext,
};
pub use model::{
    DiagnosticSeverity, GraphCommentView, GraphDiagnosticBadge, GraphId, GraphNodeView,
    GraphPinView, GraphViewModel, GraphWireView, NodeKey, PinDirection, PinKey, PinShape,
    RerouteAnchor, RerouteKey, WireKey, WireKind,
};
pub use tokens::{
    GridPattern, GridStyleTokens, WireQualityConfig, WireStyleTokens,
};
