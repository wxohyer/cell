//! Unified per-frame CPU & GPU telemetry counters for `graph_canvas`.

use render::GraphGpuFrameStats;

use crate::wire_cache::WireCacheStats;

/// Per-frame telemetry snapshot displayed in `graph_studio` and benchmark harnesses.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GraphFrameTelemetry {
    pub draw_calls: u32,
    pub total_wires: usize,
    pub visible_wires: usize,
    pub culled_wires: usize,
    pub dirty_wires_uploaded: usize,
    pub core_segments: usize,
    pub orb_segments: usize,
    pub upload_bytes: u64,
    pub upload_time_us: f64,
    pub estimated_overdraw: f32,
    pub node_surface_count: u32,
    pub pin_count: u32,
    pub mounted_slot_widgets: usize,
    pub fps: f32,
}

impl GraphFrameTelemetry {
    pub fn from_stats(
        wire_cache: WireCacheStats,
        gpu: GraphGpuFrameStats,
        upload_time_us: f64,
        mounted_slot_widgets: usize,
        fps: f32,
    ) -> Self {
        Self {
            draw_calls: gpu.draw_calls,
            total_wires: wire_cache.total_wires,
            visible_wires: wire_cache.visible_wires,
            culled_wires: wire_cache.culled_wires,
            dirty_wires_uploaded: wire_cache.dirty_wires,
            core_segments: wire_cache.core_segments,
            orb_segments: wire_cache.orb_segments,
            upload_bytes: gpu.wire_upload.uploaded_bytes + gpu.surface_upload_bytes,
            upload_time_us,
            estimated_overdraw: wire_cache.estimated_overdraw,
            node_surface_count: gpu.node_surface_count,
            pin_count: gpu.pin_count,
            mounted_slot_widgets,
            fps,
        }
    }

    pub fn format_summary(&self) -> String {
        format!(
            "DC:{} | Segs:{} (Orb:{}) | Wires:{}/{} (Culled:{}, Dirty:{}/{}) | Up:{:.1}KB/{:.0}µs | Overdraw:{:.2}x",
            self.draw_calls,
            self.core_segments,
            self.orb_segments,
            self.visible_wires,
            self.total_wires,
            self.culled_wires,
            self.dirty_wires_uploaded,
            self.total_wires.max(1),
            self.upload_bytes as f64 / 1024.0,
            self.upload_time_us,
            self.estimated_overdraw,
        )
    }
}
