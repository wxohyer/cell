//! Domain-agnostic node-graph GPU rendering pipelines (`render::ui::graph`).
//!
//! - [`GraphWirePipeline`]: compact rotated OBB capsule segments with zero-loop `sdSegment`,
//!   teardrop pulse orb tail, decoupled core/orb wide-quad submission, and dual-stage
//!   `Depth24Plus` depth deduplication.
//! - [`GraphGridPipeline`]: single fullscreen triangle (3 vertices, zero Vertex Buffer)
//!   analytic `fwidth(worldPos)` infinite grid with `log(zoom)` multi-level cross-fade
//!   and Early-Z depth rejection behind opaque nodes.
//! - [`GraphCanvasGpuTarget`]: composite offscreen `ExternalImageId` target combining
//!   Early-Z node prepass, grid, comments, wires, and 96B `SurfaceInstanceCompact` node shells.

pub mod canvas_target;
pub mod grid_pipeline;
pub mod pin_pipeline;
pub mod wire_pipeline;

pub use canvas_target::{GraphCanvasDrawData, GraphCanvasGpuTarget, GraphGpuFrameStats};
pub use grid_pipeline::{GRAPH_GRID_WGSL_SOURCE, GraphGridPipeline};
pub use pin_pipeline::{GRAPH_PIN_WGSL_SOURCE, GraphPinPipeline};
pub use wire_pipeline::{GRAPH_WIRE_WGSL_SOURCE, GraphWirePipeline, WireUploadStats};
