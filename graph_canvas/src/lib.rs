//! Domain-agnostic node-graph canvas kernel (`graph_canvas`).
//!
//! Strictly layered above `math` / `cell_graphics` / `eui_font` / `eui` / `render`,
//! with zero dependencies on `blueprint*`, `db`, `cell_project`, or any VM/Wasm runtime.
//! Hosts (Blueprint, Shader Graph, Geometry Nodes, etc.) bind via [`GraphViewModel`],
//! [`GraphHostDelegate`], [`SlotWidgetBuilder`], and [`GraphDiagnosticBadge`].

pub mod camera;
pub mod delegate;
pub mod dissolve;
pub mod field_feedback;
pub mod model;
pub mod node_layout;
pub mod selection;
pub mod telemetry;
pub mod text;
pub mod tokens;
pub mod touch;
pub mod wire_cache;

pub use camera::{
    BOUNCE_SPRING_OMEGA, BOUNCE_SPRING_OMEGA_MAX, BOUNCE_SPRING_OMEGA_MIN, CAMERA_BOUNCE_STOP_PX,
    CAMERA_BOUNCE_STOP_VEL, CAMERA_MICRO_STRETCH_MAX, CAMERA_RUBBER_BAND_COEFF,
    CanvasStretchTransform, GraphCamera, GraphCameraConfig, ScrollPhase,
};
pub use delegate::{
    ConnectDecision, GraphCommand, GraphHostDelegate, NullSlotWidgetBuilder, SlotWidgetBuilder,
    SlotWidgetContext,
};
pub use dissolve::{
    DissolveConfig, DissolvingNode, DissolvingNodePin, MAX_DISSOLVE_GHOSTS, MAX_DISSOLVE_PARTICLES,
    NodeDissolveState, paint_dissolving_nodes,
};
pub use field_feedback::{PinFieldCandidate, PinFieldConfig, PinFieldFeedback, PinFieldOutcome};
pub use model::{
    DiagnosticSeverity, GraphCommentView, GraphDiagnosticBadge, GraphId, GraphNodeView,
    GraphPinView, GraphViewModel, GraphWireView, NodeKey, PinDirection, PinKey, PinShape,
    RerouteAnchor, RerouteKey, WireKey, WireKind,
};
pub use node_layout::{
    CachedNodeGeometry, CachedPinLocal, DEFAULT_NODE_HEADER_HEIGHT, DEFAULT_PIN_RADIUS_WORLD,
    DEFAULT_PIN_ROW_GAP, LOD_WIDGET_MIN_ZOOM, NodeBatchParams, NodeLayoutCache, NodePinGpuBatch,
    NodePinInteractionState,
};
pub use selection::{
    GraphSelectionIntent, GraphSelectionState, MARQUEE_DRAG_THRESHOLD_SQ, MarqueeMatchMode,
    MarqueeSession, selection_or_all_world_bounds,
};
pub use telemetry::{GraphFrameTelemetry, SURFACE_INSTANCE_COMPACT_BYTES};
pub use text::{
    GraphLabelKind, ProjectedGraphLabel, ShapedLabelRun, TEXT_FADE_FULL_PX, TEXT_FADE_MIN_PX,
    TEXT_SETTLE_REBAKE_MS, TextProjectParams, ZoomDecoupledTextCache, ZoomTextConfig,
    ZoomTextTrackMode, format_tabular_numeric,
};
pub use tokens::{
    GridPattern, GridStyleTokens, InteractionTokens, NodeHeaderStyle, NodeStyleTokens,
    PerfToggleConfig, STUDIO_PRESET_SCHEMA_VERSION, StudioPreset, WireQualityConfig,
    WireStyleTokens,
};
pub use touch::{
    DEFAULT_MAGNETIC_SNAP_RADIUS_PX, DEFAULT_RETICLE_OFFSET_PX, FloatingPinBubble,
    PortPickerCandidate, PortPickerPopup, TabletTouchConfig, TabletWireInteraction,
};
pub use wire_cache::{
    MAX_RETRACTING_WIRES, RETRACT_WIRE_DURATION_SECS, RETRACT_WIRE_FADE_SECS, RetractingWire,
    WireCacheStats, WireGeometryCache, WireHit, WireRebuildTrigger, WireSyncParams,
    endpoint_delete_radius_px, trim_polyline_by_fraction, wire_span_control_points,
};
