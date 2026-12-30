//! Domain-agnostic node-graph canvas kernel (`graph_canvas`).
//!
//! Strictly layered above `math` / `cell_graphics` / `eui_font` / `eui` / `render`,
//! with zero dependencies on `blueprint*`, `db`, `cell_project`, or any VM/Wasm runtime.
//! Hosts (Blueprint, Shader Graph, Geometry Nodes, etc.) bind via [`GraphViewModel`],
//! [`GraphHostDelegate`], [`SlotWidgetBuilder`], and [`GraphDiagnosticBadge`].

pub mod camera;
pub mod delegate;
pub mod model;
pub mod telemetry;
pub mod tokens;
pub mod wire_cache;

pub use camera::{
    CAMERA_BOUNCE_STOP_PX, CAMERA_BOUNCE_STOP_VEL, CAMERA_MICRO_STRETCH_MAX, GraphCamera,
    GraphCameraConfig, ScrollPhase,
};
pub use delegate::{
    ConnectDecision, GraphCommand, GraphHostDelegate, NullSlotWidgetBuilder, SlotWidgetBuilder,
    SlotWidgetContext,
};
pub use model::{
    DiagnosticSeverity, GraphCommentView, GraphDiagnosticBadge, GraphId, GraphNodeView,
    GraphPinView, GraphViewModel, GraphWireView, NodeKey, PinDirection, PinKey, PinShape,
    RerouteAnchor, RerouteKey, WireKey, WireKind,
};
pub use telemetry::GraphFrameTelemetry;
pub use tokens::{GridPattern, GridStyleTokens, WireQualityConfig, WireStyleTokens};
pub use wire_cache::{
    WireCacheStats, WireGeometryCache, WireHit, WireRebuildTrigger, wire_span_control_points,
};
