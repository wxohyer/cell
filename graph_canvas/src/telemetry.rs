//! Unified per-frame CPU, GPU, and estimated VRAM telemetry counters for `graph_canvas`.

use cell_graphics::{GraphPinInstance, WireSegInstance};
use render::GraphGpuFrameStats;

use crate::wire_cache::WireCacheStats;

/// Compact GPU byte stride for one 96B `SurfaceInstanceCompact` node/comment shell.
pub const SURFACE_INSTANCE_COMPACT_BYTES: u64 = 96;

/// Per-frame telemetry snapshot displayed in `graph_studio` and benchmark harnesses.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GraphFrameTelemetry {
    pub draw_calls: u32,
    pub total_wires: usize,
    pub visible_wires: usize,
    pub culled_wires: usize,
    pub dirty_wires_uploaded: usize,
    /// Active core OBB segments submitted to GPU (after viewport culling).
    pub core_segments: usize,
    /// Total active OBB segments across all wires BEFORE viewport culling.
    pub unculled_core_segments: usize,
    pub orb_segments: usize,
    pub upload_bytes: u64,
    pub upload_time_us: f64,
    pub cpu_layout_ms: f64,
    pub text_layout_ms: f64,
    /// Estimated GPU buffer + offscreen target VRAM footprint in bytes.
    pub estimated_vram_bytes: u64,
    pub estimated_overdraw: f32,
    pub node_surface_count: u32,
    pub pin_count: u32,
    pub mounted_slot_widgets: usize,
    pub fps: f32,
}

impl GraphFrameTelemetry {
    /// Computes estimated VRAM bytes from active GPU buffers and offscreen color+depth targets.
    pub fn estimate_vram_bytes(
        node_surfaces: u32,
        pins: u32,
        core_segments: usize,
        orb_segments: usize,
        viewport_phys_size: (u32, u32),
    ) -> u64 {
        let surf_bytes = u64::from(node_surfaces) * SURFACE_INSTANCE_COMPACT_BYTES;
        let pin_bytes = u64::from(pins) * std::mem::size_of::<GraphPinInstance>() as u64;
        let wire_bytes =
            (core_segments + orb_segments) as u64 * std::mem::size_of::<WireSegInstance>() as u64;
        // Offscreen RGBA8 (4B/px) + Depth24Plus (4B/px) = 8B/px.
        let rt_bytes = u64::from(viewport_phys_size.0) * u64::from(viewport_phys_size.1) * 8;
        surf_bytes + pin_bytes + wire_bytes + rt_bytes
    }

    pub fn from_stats(
        wire_cache: WireCacheStats,
        gpu: GraphGpuFrameStats,
        upload_time_us: f64,
        mounted_slot_widgets: usize,
        fps: f32,
    ) -> Self {
        let estimated_vram_bytes = Self::estimate_vram_bytes(
            gpu.node_surface_count,
            gpu.pin_count,
            wire_cache.core_segments,
            wire_cache.orb_segments,
            (0, 0),
        );
        Self {
            draw_calls: gpu.draw_calls,
            total_wires: wire_cache.total_wires,
            visible_wires: wire_cache.visible_wires,
            culled_wires: wire_cache.culled_wires,
            dirty_wires_uploaded: wire_cache.dirty_wires,
            core_segments: wire_cache.core_segments,
            unculled_core_segments: wire_cache.unculled_core_segments,
            orb_segments: wire_cache.orb_segments,
            upload_bytes: gpu.wire_upload.uploaded_bytes + gpu.surface_upload_bytes,
            upload_time_us,
            cpu_layout_ms: 0.0,
            text_layout_ms: 0.0,
            estimated_vram_bytes,
            estimated_overdraw: wire_cache.estimated_overdraw,
            node_surface_count: gpu.node_surface_count,
            pin_count: gpu.pin_count,
            mounted_slot_widgets,
            fps,
        }
    }

    /// Attaches CPU layout timing, text projection timing, and physical viewport VRAM estimate.
    pub fn with_extended_metrics(
        mut self,
        cpu_layout_ms: f64,
        text_layout_ms: f64,
        viewport_phys_size: (u32, u32),
    ) -> Self {
        self.cpu_layout_ms = cpu_layout_ms;
        self.text_layout_ms = text_layout_ms;
        self.estimated_vram_bytes = Self::estimate_vram_bytes(
            self.node_surface_count,
            self.pin_count,
            self.core_segments,
            self.orb_segments,
            viewport_phys_size,
        );
        self
    }

    pub fn format_summary(&self) -> String {
        format!(
            "DC:{} | Segs:{}/{} (Orb:{}) | Wires:{}/{} (Culled:{}, Dirty:{}/{}) | Up:{:.1}KB/{:.0}µs | VRAM:{:.1}MB | Overdraw:{:.2}x",
            self.draw_calls,
            self.core_segments,
            self.unculled_core_segments.max(self.core_segments),
            self.orb_segments,
            self.visible_wires,
            self.total_wires,
            self.culled_wires,
            self.dirty_wires_uploaded,
            self.total_wires.max(1),
            self.upload_bytes as f64 / 1024.0,
            self.upload_time_us,
            self.estimated_vram_bytes as f64 / (1024.0 * 1024.0),
            self.estimated_overdraw,
        )
    }
}
