//! CPU paint plans for opt-in, single-level UI surfaces.
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use cell_graphics::{
    GlyphQuad, UiMesh, Vertex,
    paint_image::{ExternalImageId, PaintImage},
};
use math::{Rect, Vec2};

use crate::icon_resources::{IconPaintReads, PreparedIconFrame};
use crate::{SharedUiMesh, TextureVersion, WidgetId, renderer};

/// Rendering policy for a mounted container. A new scene draws directly unless
/// a container explicitly opts in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UiSurfacePolicy {
    #[default]
    Direct,
    Cached,
}

/// Paint for one visible container generation. The host owns its GPU allocation.
#[derive(Clone, Debug)]
pub struct UiSurfacePlan {
    pub owner: WidgetId,
    pub image: ExternalImageId,
    pub generation: u64,
    /// Pixel-aligned destination in the unchanged scene coordinate system.
    pub rect: Rect,
    pub logical_size: Vec2,
    pub physical_size: [u32; 2],
    /// Paint in surface-local coordinates, ready for the usual UI atlas sampling.
    pub mesh: SharedUiMesh,
    /// The current main mesh contains the resident image's sampling quad.
    pub sampled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiSurfaceFallbackReason {
    ExternalImage,
    PreparedImage,
    CaptureBudget,
    InvalidGeometry,
    Transformed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiSurfaceFallback {
    pub owner: WidgetId,
    pub reason: UiSurfaceFallbackReason,
}

const MAX_SURFACE_SIDE: u32 = 4096;
const MAX_SURFACE_PIXELS: u32 = 8 * 1024 * 1024;
const MAX_CAPTURE_ELEMENTS: usize = 1_000_000;
const MAX_VISIBLE_SURFACES: usize = 32;

struct Surface {
    image: ExternalImageId,
    generation: u64,
    ready: bool,
    bounds: Option<Rect>,
    clip: Option<Rect>,
    viewport: Option<Rect>,
    dpr: f32,
    geometry: Vec<(WidgetId, Rect)>,
    icon_reads: IconPaintReads,
}

pub(crate) struct UiSurfaces {
    enabled: bool,
    registered: HashMap<WidgetId, Surface>,
    visible: Vec<UiSurfacePlan>,
    previous: HashMap<WidgetId, UiSurfacePlan>,
    fallbacks: Vec<UiSurfaceFallback>,
    blocked: HashSet<WidgetId>,
    all_blocked: bool,
}

impl Default for UiSurfaces {
    fn default() -> Self {
        Self {
            enabled: true,
            registered: HashMap::new(),
            visible: Vec::new(),
            previous: HashMap::new(),
            fallbacks: Vec::new(),
            blocked: HashSet::new(),
            all_blocked: false,
        }
    }
}

impl UiSurfaces {
    pub(crate) fn set_policy(&mut self, owner: WidgetId, policy: UiSurfacePolicy) -> bool {
        match policy {
            UiSurfacePolicy::Direct => self.registered.remove(&owner).is_some(),
            UiSurfacePolicy::Cached => {
                let std::collections::hash_map::Entry::Vacant(entry) = self.registered.entry(owner)
                else {
                    return false;
                };
                entry.insert(Surface {
                    image: ExternalImageId::new(),
                    generation: 0,
                    ready: false,
                    bounds: None,
                    clip: None,
                    viewport: None,
                    dpr: 0.0,
                    geometry: Vec::new(),
                    icon_reads: IconPaintReads::default(),
                });
                true
            }
        }
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) -> bool {
        if self.enabled == enabled {
            return false;
        }
        self.enabled = enabled;
        self.invalidate_residency();
        true
    }

    pub(crate) fn set_ready(
        &mut self,
        image: ExternalImageId,
        generation: u64,
        ready: bool,
    ) -> bool {
        let Some(plan) = self
            .visible
            .iter()
            .find(|plan| plan.image == image && plan.generation == generation)
        else {
            return false;
        };
        let Some(surface) = self.registered.get_mut(&plan.owner) else {
            return false;
        };
        if surface.image != image || surface.generation != generation || surface.ready == ready {
            return false;
        }
        surface.ready = ready;
        plan.sampled != ready
    }

    pub(crate) fn invalidate_residency(&mut self) -> bool {
        for surface in self.registered.values_mut() {
            surface.ready = false;
        }
        self.visible.iter().any(|plan| plan.sampled)
    }

    pub(crate) fn plans(&self) -> &[UiSurfacePlan] {
        &self.visible
    }

    pub(crate) fn fallbacks(&self) -> &[UiSurfaceFallback] {
        &self.fallbacks
    }

    pub(crate) fn has_boundaries(&self) -> bool {
        self.enabled && !self.registered.is_empty()
    }

    pub(crate) fn contains(&self, owner: WidgetId) -> bool {
        self.enabled && self.registered.contains_key(&owner)
    }

    pub(crate) fn owners(&self) -> impl Iterator<Item = WidgetId> + '_ {
        self.registered.keys().copied()
    }

    pub(crate) fn retain_mounted(&mut self, mut mounted: impl FnMut(WidgetId) -> bool) -> bool {
        let previous = self.registered.len();
        self.registered.retain(|owner, _| mounted(*owner));
        let removed = previous != self.registered.len();
        removed && self.enabled
    }

    pub(crate) fn block_reuse(&mut self, owners: impl IntoIterator<Item = WidgetId>) {
        self.blocked.extend(owners);
    }

    pub(crate) fn block_all_reuse(&mut self) {
        self.all_blocked = true;
    }

    pub(crate) fn begin_frame(&mut self) {
        debug_assert!(self.previous.is_empty());
        self.previous
            .extend(self.visible.drain(..).map(|plan| (plan.owner, plan)));
        self.fallbacks.clear();
    }

    pub(crate) fn finish_frame(&mut self, font: TextureVersion, images: TextureVersion) {
        self.blocked.clear();
        self.all_blocked = false;
        for (owner, _) in self.previous.drain() {
            if let Some(surface) = self.registered.get_mut(&owner) {
                surface.ready = false;
            }
        }
        self.rebase(font, images);
    }

    pub(crate) fn rebase(&mut self, font: TextureVersion, images: TextureVersion) {
        for plan in &mut self.visible {
            if !renderer::mesh_sampling_current(&plan.mesh, font, Some(images))
                && renderer::validate_mesh(&plan.mesh, font, Some(images)).is_ok()
            {
                renderer::rebase_mesh(Arc::make_mut(&mut plan.mesh), font, Some(images))
                    .expect("surface sampling was validated");
            }
        }
    }

    pub(crate) fn needs_resource_repaint(
        &self,
        font: TextureVersion,
        images: TextureVersion,
    ) -> bool {
        self.visible
            .iter()
            .any(|plan| renderer::validate_mesh(&plan.mesh, font, Some(images)).is_err())
    }

    pub(crate) fn needs_icon_repaint(&self, icons: &PreparedIconFrame) -> bool {
        self.visible.iter().any(|plan| {
            self.registered
                .get(&plan.owner)
                .is_some_and(|surface| !surface.icon_reads.matches(Some(icons)))
        })
    }

    pub(crate) fn fallback(&mut self, owner: WidgetId, reason: UiSurfaceFallbackReason) {
        self.fallbacks.push(UiSurfaceFallback { owner, reason });
    }

    pub(crate) fn can_capture(
        &mut self,
        owner: WidgetId,
        bounds: Rect,
        viewport: Rect,
        dpr: f32,
    ) -> bool {
        if self.visible.iter().any(|plan| plan.owner == owner) {
            return false;
        }
        if self.visible.len() >= MAX_VISIBLE_SURFACES {
            self.fallback(owner, UiSurfaceFallbackReason::CaptureBudget);
            return false;
        }
        match aligned_rect(bounds, viewport, dpr) {
            Ok(rect) => rect.is_some(),
            Err(reason) => {
                self.fallback(owner, reason);
                false
            }
        }
    }

    pub(crate) fn reuse_ready(
        &mut self,
        owner: WidgetId,
        bounds: Rect,
        viewport: Rect,
        clip: Option<Rect>,
        dpr: f32,
        geometry: &[(WidgetId, Rect)],
        font: TextureVersion,
        images: TextureVersion,
        icons: Option<&PreparedIconFrame>,
    ) -> Option<(ExternalImageId, Rect)> {
        let previous = self.previous.get(&owner)?;
        let surface = self.registered.get(&owner)?;
        let reason = if self.all_blocked {
            Some("global invalidation")
        } else if self.blocked.contains(&owner) {
            Some("paint invalidation")
        } else if !surface.ready {
            Some("waiting for residency")
        } else if surface.bounds != Some(bounds)
            || surface.viewport != Some(viewport)
            || surface.dpr != dpr
            || surface.clip != clip
        {
            Some("surface placement")
        } else if surface.geometry != geometry {
            Some("child placement")
        } else if renderer::validate_mesh(&previous.mesh, font, Some(images)).is_err() {
            Some("atlas coordinates")
        } else if !surface.icon_reads.matches(icons) {
            Some("icon binding")
        } else {
            None
        };
        if let Some(reason) = reason {
            log::debug!(target: "cell_ui_surface", "reuse deferred owner={owner:?} reason={reason}");
            return None;
        }
        let mut plan = self.previous.remove(&owner).expect("reusable plan");
        let quad = (plan.image, plan.rect);
        plan.sampled = false;
        self.visible.push(plan);
        Some(quad)
    }

    pub(crate) fn capture(
        &mut self,
        owner: WidgetId,
        bounds: Rect,
        viewport: Rect,
        clip: Option<Rect>,
        dpr: f32,
        geometry: Vec<(WidgetId, Rect)>,
        mut mesh: UiMesh,
        font: TextureVersion,
        images: TextureVersion,
        icon_reads: IconPaintReads,
    ) -> Option<(ExternalImageId, Rect, bool)> {
        use UiSurfaceFallbackReason::*;
        if mesh.is_empty() {
            return None;
        }
        if mesh.vertices.len() + mesh.indices.len() + mesh.glyphs.len() > MAX_CAPTURE_ELEMENTS {
            self.fallback(owner, CaptureBudget);
            return None;
        }
        if mesh
            .paint_images
            .iter()
            .any(|source| matches!(source, PaintImage::External(_)))
        {
            self.fallback(owner, ExternalImage);
            return None;
        }
        if !mesh.paint_images.is_empty() {
            self.fallback(owner, PreparedImage);
            return None;
        }

        let capture = capture_rect(&mesh, bounds, viewport, dpr);
        let (rect, logical_size, physical_size) = match capture {
            Ok(Some(capture)) => capture,
            Ok(None) => return None,
            Err(reason) => {
                self.fallback(owner, reason);
                return None;
            }
        };
        localize(&mut mesh, rect.min, logical_size);

        let surface = self.registered.get_mut(&owner).expect("registered surface");
        let same_dpr = surface.dpr == dpr;
        surface.bounds = Some(bounds);
        surface.viewport = Some(viewport);
        surface.clip = clip;
        surface.dpr = dpr;
        surface.geometry = geometry;
        surface.icon_reads = icon_reads;
        let previous = self.previous.remove(&owner);
        let previous_mesh = previous
            .filter(|plan| {
                same_dpr
                    && plan.image == surface.image
                    && plan.logical_size == logical_size
                    && plan.physical_size == physical_size
                    && renderer::validate_mesh(&plan.mesh, font, Some(images)).is_ok()
            })
            .map(|plan| plan.mesh);
        let same_paint =
            previous_mesh.filter(|previous| paint_matches(previous, &mesh, font, images));
        let mesh = if let Some(previous) = same_paint {
            if renderer::mesh_sampling_current(&previous, font, Some(images)) {
                previous
            } else {
                Arc::new(mesh)
            }
        } else {
            surface.ready = false;
            surface.generation = surface
                .generation
                .checked_add(1)
                .expect("UI surface generations exhausted");
            Arc::new(mesh)
        };
        self.visible.push(UiSurfacePlan {
            owner,
            image: surface.image,
            generation: surface.generation,
            rect,
            logical_size,
            physical_size,
            mesh,
            sampled: false,
        });
        Some((surface.image, rect, surface.ready))
    }

    pub(crate) fn mark_sampled(&mut self, owner: WidgetId) {
        if let Some(plan) = self.visible.last_mut()
            && plan.owner == owner
        {
            plan.sampled = true;
        }
    }
}

/// Match shader inputs and ordered draws.
/// Atlas growth can change normalized coordinates without changing existing texels.
fn paint_matches(
    previous: &UiMesh,
    current: &UiMesh,
    font: TextureVersion,
    images: TextureVersion,
) -> bool {
    let mut rebased;
    let previous = if renderer::mesh_sampling_current(previous, font, Some(images)) {
        previous
    } else {
        rebased = previous.clone();
        if renderer::rebase_mesh(&mut rebased, font, Some(images)).is_err() {
            return false;
        }
        &rebased
    };
    previous.vertices == current.vertices
        && previous.indices == current.indices
        && previous.glyphs == current.glyphs
        && previous.draw_ranges == current.draw_ranges
}

fn finite_point(point: Vec2) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

fn min_point(a: Vec2, b: Vec2) -> Vec2 {
    Vec2::new(a.x.min(b.x), a.y.min(b.y))
}

fn max_point(a: Vec2, b: Vec2) -> Vec2 {
    Vec2::new(a.x.max(b.x), a.y.max(b.y))
}

fn intersection(a: Rect, b: Rect) -> Option<Rect> {
    let min = max_point(a.min, b.min);
    let max = min_point(a.max, b.max);
    (max.x > min.x && max.y > min.y).then(|| Rect::from_min_max(min, max))
}

fn triangle_bounds(triangle: [Vertex; 3]) -> Option<Rect> {
    let [a, b, c] = triangle;
    let bounds = Rect::from_min_max(
        min_point(min_point(a.pos, b.pos), c.pos),
        max_point(max_point(a.pos, b.pos), c.pos),
    );
    if a.clip_min == b.clip_min
        && a.clip_min == c.clip_min
        && a.clip_max == b.clip_max
        && a.clip_max == c.clip_max
    {
        intersection(bounds, Rect::from_min_max(a.clip_min, a.clip_max))
    } else {
        // A custom mesh can interpolate its clip attributes across the triangle.
        Some(bounds)
    }
}

fn glyph_bounds(glyph: &GlyphQuad) -> Option<Rect> {
    intersection(
        Rect::from_min_max(glyph.min, glyph.max),
        Rect::from_min_max(glyph.clip_min, glyph.clip_max),
    )
}

fn capture_rect(
    mesh: &UiMesh,
    bounds: Rect,
    viewport: Rect,
    dpr: f32,
) -> Result<Option<(Rect, Vec2, [u32; 2])>, UiSurfaceFallbackReason> {
    use UiSurfaceFallbackReason::*;
    if mesh.vertices.iter().any(|v| !finite_point(v.pos))
        || mesh
            .glyphs
            .iter()
            .any(|g| !finite_point(g.min) || !finite_point(g.max))
    {
        return Err(InvalidGeometry);
    }
    let mut extent = intersection(bounds, viewport);
    // Include visible strokes and shadow outside the container's layout box.
    // The paint already includes the original ancestor and descendant clips.
    for indices in mesh.indices.chunks_exact(3) {
        let vertices = [
            mesh.vertices.get(indices[0] as usize),
            mesh.vertices.get(indices[1] as usize),
            mesh.vertices.get(indices[2] as usize),
        ];
        let [Some(a), Some(b), Some(c)] = vertices else {
            return Err(InvalidGeometry);
        };
        extend_bounds(&mut extent, triangle_bounds([*a, *b, *c]), viewport);
    }
    for glyph in &mesh.glyphs {
        extend_bounds(&mut extent, glyph_bounds(glyph), viewport);
    }
    let Some(extent) = extent else {
        return Ok(None);
    };
    aligned_rect(extent, viewport, dpr)
}

fn aligned_rect(
    bounds: Rect,
    viewport: Rect,
    dpr: f32,
) -> Result<Option<(Rect, Vec2, [u32; 2])>, UiSurfaceFallbackReason> {
    use UiSurfaceFallbackReason::*;
    if !finite_point(bounds.min)
        || !finite_point(bounds.max)
        || !finite_point(viewport.min)
        || !finite_point(viewport.max)
        || bounds.width() < 0.0
        || bounds.height() < 0.0
        || !dpr.is_finite()
        || dpr <= 0.0
    {
        return Err(InvalidGeometry);
    }
    let Some(extent) = intersection(bounds, viewport) else {
        return Ok(None);
    };
    let min = Vec2::new((extent.min.x * dpr).floor(), (extent.min.y * dpr).floor());
    let max = Vec2::new((extent.max.x * dpr).ceil(), (extent.max.y * dpr).ceil());
    let pixels = max - min;
    if !finite_point(pixels) || pixels.x <= 0.0 || pixels.y <= 0.0 {
        return Err(InvalidGeometry);
    }
    let physical_size = [pixels.x as u32, pixels.y as u32];
    if physical_size.iter().any(|&side| side > MAX_SURFACE_SIDE)
        || physical_size[0] * physical_size[1] > MAX_SURFACE_PIXELS
    {
        return Err(CaptureBudget);
    }
    Ok(Some((
        Rect::from_min_max(min / dpr, max / dpr),
        pixels / dpr,
        physical_size,
    )))
}

fn extend_bounds(extent: &mut Option<Rect>, bounds: Option<Rect>, viewport: Rect) {
    if let Some(bounds) = bounds.and_then(|bounds| intersection(bounds, viewport)) {
        *extent = Some(extent.map_or(bounds, |old| {
            Rect::from_min_max(
                min_point(old.min, bounds.min),
                max_point(old.max, bounds.max),
            )
        }));
    }
}

fn localize(mesh: &mut UiMesh, origin: Vec2, size: Vec2) {
    // Normalize clips so a changed window extent outside this surface cannot
    // invalidate identical visible pixels. Preserve custom per-triangle clips.
    for vertex in &mut mesh.vertices {
        vertex.pos -= origin;
    }
    for indices in mesh.indices.chunks_exact(3) {
        let [a, b, c] = [
            mesh.vertices[indices[0] as usize],
            mesh.vertices[indices[1] as usize],
            mesh.vertices[indices[2] as usize],
        ];
        if a.clip_min != b.clip_min
            || a.clip_min != c.clip_min
            || a.clip_max != b.clip_max
            || a.clip_max != c.clip_max
        {
            // Interpolated clip planes cannot be clamped vertex by vertex.
            // Keep them in local coordinates and let the target bound the draw.
            for vertex in &mut mesh.vertices {
                vertex.clip_min -= origin;
                vertex.clip_max -= origin;
            }
            localize_glyphs(&mut mesh.glyphs, origin, size);
            return;
        }
    }
    for vertex in &mut mesh.vertices {
        vertex.clip_min = max_point(vertex.clip_min - origin, Vec2::ZERO);
        vertex.clip_max = min_point(vertex.clip_max - origin, size);
    }
    localize_glyphs(&mut mesh.glyphs, origin, size);
}

fn localize_glyphs(glyphs: &mut [GlyphQuad], origin: Vec2, size: Vec2) {
    for glyph in glyphs {
        glyph.min -= origin;
        glyph.max -= origin;
        glyph.clip_min = max_point(glyph.clip_min - origin, Vec2::ZERO);
        glyph.clip_max = min_point(glyph.clip_max - origin, size);
    }
}

#[cfg(test)]
mod tests;
