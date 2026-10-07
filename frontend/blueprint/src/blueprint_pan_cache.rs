//! Rebuildable view-local paint projection. Camera translation is never an author edit.
use crate::blueprint_paint::BlueprintPaint;
use crate::blueprint_surface::wire_feedback::{WirePreview, presented_edges};
use blueprint_editor::{BlueprintEditor, NodeId};
use cell_graphics::UiMesh;
use eui::Renderer;
use math::{Rect, Vec2};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub(crate) struct PanCache {
    document: Option<Arc<BlueprintEditor>>,
    epoch: u64,
    wire_preview: Option<WirePreview>,
    selected: Vec<NodeId>,
    scale: f32,
    icons: Option<eui::IconPaintStamp>,
    mesh: Arc<UiMesh>,
    rejected: bool,
    byte_budget: usize,
    pub rebuilds: u64,
    pub hits: u64,
}

impl Default for PanCache {
    fn default() -> Self {
        Self {
            document: None,
            epoch: 0,
            wire_preview: None,
            selected: Vec::new(),
            scale: 0.,
            icons: None,
            mesh: Arc::default(),
            rejected: false,
            byte_budget: 64 * 1024 * 1024,
            rebuilds: 0,
            hits: 0,
        }
    }
}

impl PanCache {
    #[cfg(test)]
    pub fn paint(
        &mut self,
        r: &mut Renderer,
        document: &Arc<BlueprintEditor>,
        epoch: u64,
        selected: Option<NodeId>,
        viewport: Rect,
        transform: (Vec2, f32),
    ) -> bool {
        let (origin, scale) = transform;
        self.prepare(r, document, epoch, selected, scale)
            && r.draw_mesh_translated_clipped(&self.mesh, viewport, origin)
                .is_ok()
    }

    pub fn mesh(&self) -> &Arc<UiMesh> {
        &self.mesh
    }

    #[cfg(test)]
    pub fn prepare(
        &mut self,
        r: &mut Renderer,
        document: &Arc<BlueprintEditor>,
        epoch: u64,
        selected: Option<NodeId>,
        scale: f32,
    ) -> bool {
        self.prepare_selection(r, document, epoch, selected.as_slice(), scale)
    }

    /// Build once at the current zoom; CPU replay and the retained GPU layer
    /// consume the same immutable geometry, complete selection, and atlas provenance.
    #[cfg(test)]
    pub fn prepare_selection(
        &mut self,
        r: &mut Renderer,
        document: &Arc<BlueprintEditor>,
        epoch: u64,
        selected: &[NodeId],
        scale: f32,
    ) -> bool {
        self.prepare_selection_with_wires(r, document, epoch, selected, scale, None)
    }

    pub(crate) fn prepare_selection_with_wires(
        &mut self,
        r: &mut Renderer,
        document: &Arc<BlueprintEditor>,
        epoch: u64,
        selected: &[NodeId],
        scale: f32,
        wire_preview: Option<WirePreview>,
    ) -> bool {
        // Larger documents retain their existing visible-only path instead of allocating an unbounded cache.
        if document.nodes.len() > 1024 || document.connections.len() > 4096 {
            return false;
        }
        let valid = self
            .document
            .as_ref()
            .is_some_and(|old| Arc::ptr_eq(old, document))
            && self.epoch == epoch
            && self.wire_preview == wire_preview
            && self.selected == selected
            && self.scale == scale
            && self.icons == r.icon_paint_stamp()
            && (self.rejected || r.mesh_is_reusable(&self.mesh));
        if valid && self.rejected {
            return false;
        }
        if !valid {
            let nodes: BTreeMap<_, _> = document.nodes.iter().map(|n| (n.id, n)).collect();
            let connected: BTreeSet<_> = presented_edges(document, wire_preview)
                .flat_map(|e| [(e.from_node, e.from_pin), (e.to_node, e.to_pin)])
                .collect();
            let mesh = r.capture_unclipped(|r| {
                for edge in presented_edges(document, wire_preview) {
                    let (Some(from), Some(to)) =
                        (nodes.get(&edge.from_node), nodes.get(&edge.to_node))
                    else {
                        continue;
                    };
                    let Some(a) = BlueprintPaint::pin_screen_position(
                        from,
                        from.position,
                        edge.from_pin,
                        Vec2::ZERO,
                        scale,
                    ) else {
                        continue;
                    };
                    let Some(b) = BlueprintPaint::pin_screen_position(
                        to,
                        to.position,
                        edge.to_pin,
                        Vec2::ZERO,
                        scale,
                    ) else {
                        continue;
                    };
                    BlueprintPaint::draw_wire(r, a, b, edge.data_type, 1.);
                }
                let all =
                    Rect::from_min_max(Vec2::splat(f32::NEG_INFINITY), Vec2::splat(f32::INFINITY));
                for node in &document.nodes {
                    BlueprintPaint::draw_node_with_pin_state(
                        r,
                        &connected,
                        all,
                        node,
                        selected.contains(&node.id),
                        node.position,
                        (Vec2::ZERO, scale),
                    );
                }
            });
            let bytes = mesh.vertices.len() * std::mem::size_of::<cell_graphics::Vertex>()
                + mesh.indices.len() * 4
                + mesh.glyphs.len() * std::mem::size_of::<cell_graphics::GlyphQuad>();
            self.document = Some(document.clone());
            self.epoch = epoch;
            self.wire_preview = wire_preview;
            self.selected = selected.to_vec();
            self.scale = scale;
            self.icons = r.icon_paint_stamp();
            self.rejected = bytes > self.byte_budget;
            if self.rejected {
                // A pan must not rebuild a rejected projection before taking the fallback.
                self.mesh = Arc::default();
                return false;
            }
            self.mesh = Arc::new(mesh);
            self.rebuilds += 1;
        } else {
            self.hits += 1;
        }
        true
    }
}

#[cfg(test)]
#[path = "blueprint_pan_cache_tests.rs"]
mod tests;
