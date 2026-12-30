//! CPU paint plans for opt-in UI surfaces in dependency order.
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Weak},
};

use cell_graphics::{
    GlyphQuad, UiMesh, Vertex,
    paint_image::{ExternalImageId, PaintImage},
};
use math::{Rect, Vec2};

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
    /// Exact UI surface generations associated with the mesh image table.
    pub dependencies: Vec<UiSurfaceDependency>,
    /// An explicit consumer can request the output independently of window paint.
    pub exported: bool,
    /// Actual fallback or window paint uses a resident quad for this producer.
    pub sampled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiSurfaceDependency {
    pub image: ExternalImageId,
    pub generation: u64,
}

/// Identity and geometry of a planned surface. A device host resolves residency.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiSurfaceOutput {
    pub image: ExternalImageId,
    pub generation: u64,
    /// Changes when the owning scene arranges controls or changes portal routing.
    pub hit_revision: u64,
    pub rect: Rect,
    pub logical_size: Vec2,
    pub physical_size: [u32; 2],
}

impl UiSurfacePlan {
    /// A standalone plan conservatively couples hit validity to paint.
    /// UiScene supplies its more precise layout and portal revision.
    pub fn output(&self) -> UiSurfaceOutput {
        UiSurfaceOutput {
            image: self.image,
            generation: self.generation,
            hit_revision: self.generation,
            rect: self.rect,
            logical_size: self.logical_size,
            physical_size: self.physical_size,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiSurfaceFallbackReason {
    ExternalImage,
    PreparedImage,
    CaptureBudget,
    InvalidGeometry,
    Transformed,
    NestedDepth,
    BackdropSampling,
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
pub(crate) const MAX_SURFACE_DEPTH: usize = 8;

#[derive(Clone, Copy)]
pub(crate) struct SurfaceRegistration {
    pub owner: WidgetId,
    pub image: ExternalImageId,
    pub cached: bool,
    pub exported: bool,
    pub embedded_geometry_current: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct SurfaceGeometry {
    pub id: WidgetId,
    pub parent: Option<WidgetId>,
    pub bounds: Rect,
    pub child_translation: Vec2,
    pub visibility: crate::widgets::widget::WidgetVisibility,
    pub widget_type: &'static str,
}

#[derive(Default)]
struct EmbeddedPaintObservation {
    geometry: Vec<SurfaceGeometry>,
    seen: bool,
    dirty: bool,
    animated: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SurfacePlacement {
    pub bounds: Rect,
    pub viewport: Rect,
    pub clip: Option<Rect>,
    pub dpr: f32,
    pub paint_bounds: Option<Rect>,
}

impl SurfacePlacement {
    fn matches(self, next: Self) -> bool {
        if self.bounds != next.bounds || self.dpr != next.dpr {
            return false;
        }
        if self.viewport == next.viewport && self.clip == next.clip {
            return true;
        }
        let Some(bounds) = self
            .paint_bounds
            .filter(|bounds| Some(*bounds) == next.paint_bounds)
        else {
            return false;
        };
        // Include the full pixel alignment margin. Keep even partial clipping
        // inside the paint bounds in the placement key.
        let fringe = Vec2::splat(1.0 / self.dpr);
        let bounds = renderer::union_paint_bounds(self.bounds, bounds);
        let bounds = Rect::from_min_max(bounds.min - fringe, bounds.max + fringe);
        let viewport = |placement: Self| intersection(placement.viewport, bounds);
        let clip = |placement: Self| match placement.clip {
            Some(clip) => intersection(clip, bounds),
            None => Some(bounds),
        };
        let matches = viewport(self) == viewport(next) && clip(self) == clip(next);
        if !matches {
            log::debug!(target: "cell_ui_surface", "placement clip changed envelope={bounds:?} old_clip={:?} new_clip={:?} old_viewport={:?} new_viewport={:?}", clip(self), clip(next), viewport(self), viewport(next));
        }
        matches
    }
}

struct Surface {
    registration: SurfaceRegistration,
    generation: u64,
    ready: bool,
    sample_in_window: bool,
    placement: Option<SurfacePlacement>,
    geometry: Vec<SurfaceGeometry>,
    resource_revision: u64,
    contains_surfaces: bool,
    embedded_paint: Option<Weak<UiMesh>>,
    paint_revision: u64,
    embedded_revision: Option<u64>,
    source_geometry: Option<Vec<SurfaceGeometry>>,
    source_observation: EmbeddedPaintObservation,
}

impl Surface {
    fn new(registration: SurfaceRegistration) -> Self {
        Self {
            registration,
            generation: 0,
            ready: false,
            sample_in_window: false,
            placement: None,
            geometry: Vec::new(),
            resource_revision: 0,
            contains_surfaces: false,
            embedded_paint: None,
            paint_revision: 0,
            embedded_revision: None,
            source_geometry: None,
            source_observation: EmbeddedPaintObservation::default(),
        }
    }

    fn invalidate_embedded_paint(
        &mut self,
        owner: WidgetId,
        global: bool,
        blocked: bool,
        dirty: bool,
        unknown: bool,
        geometry_changed: bool,
    ) {
        if global || blocked || dirty || unknown || geometry_changed {
            self.paint_revision = self
                .paint_revision
                .checked_add(1)
                .expect("embedded surface paint revisions exhausted");
            log::debug!(target: "cell_ui_surface", "source invalidation owner={owner:?} revision={} global={global} blocked={blocked} dirty={dirty} unknown={unknown} geometry_changed={geometry_changed}", self.paint_revision);
        }
    }
}

pub(crate) struct UiSurfaces {
    enabled: bool,
    local_paint: bool,
    pixel_scale: Option<f32>,
    registered: HashMap<WidgetId, Surface>,
    visible: Vec<UiSurfacePlan>,
    root_export_base: Option<UiMesh>,
    imports: HashMap<ExternalImageId, Surface>,
    previous: HashMap<ExternalImageId, UiSurfacePlan>,
    fallbacks: Vec<UiSurfaceFallback>,
    blocked: HashSet<WidgetId>,
    all_blocked: bool,
    observed_surface_path: Vec<WidgetId>,
}

impl Default for UiSurfaces {
    fn default() -> Self {
        Self {
            enabled: true,
            local_paint: true,
            pixel_scale: None,
            registered: HashMap::new(),
            visible: Vec::new(),
            root_export_base: None,
            imports: HashMap::new(),
            previous: HashMap::new(),
            fallbacks: Vec::new(),
            blocked: HashSet::new(),
            all_blocked: false,
            observed_surface_path: Vec::new(),
        }
    }
}

impl UiSurfaces {
    pub(crate) fn set_policy(&mut self, owner: WidgetId, policy: UiSurfacePolicy) -> bool {
        self.set_registration(owner, |registration| {
            registration.cached = policy == UiSurfacePolicy::Cached;
        })
    }

    pub(crate) fn set_export(&mut self, owner: WidgetId, enabled: bool) -> bool {
        self.set_registration(owner, |registration| registration.exported = enabled)
    }

    fn set_registration(
        &mut self,
        owner: WidgetId,
        update: impl FnOnce(&mut SurfaceRegistration),
    ) -> bool {
        let mut registration = self.registered.get(&owner).map_or_else(
            || SurfaceRegistration {
                owner,
                image: ExternalImageId::new(),
                cached: false,
                exported: false,
                embedded_geometry_current: false,
            },
            |surface| surface.registration,
        );
        let before = (registration.cached, registration.exported);
        update(&mut registration);
        if before == (registration.cached, registration.exported) {
            return false;
        }
        if registration.cached || registration.exported {
            self.registered
                .entry(owner)
                .or_insert_with(|| Surface::new(registration))
                .registration = registration;
        } else {
            self.registered.remove(&owner);
        }
        self.block_all_reuse();
        true
    }

    pub(crate) fn registration(&self, owner: WidgetId) -> Option<SurfaceRegistration> {
        let mut registration = self.registered.get(&owner)?.registration;
        registration.cached &= self.enabled;
        (registration.cached || registration.exported).then_some(registration)
    }

    pub(crate) fn local_registration(&self, owner: WidgetId) -> Option<SurfaceRegistration> {
        if !self.local_paint {
            return None;
        }
        let mut registration = self.registration(owner)?;
        // Explicit outputs include their own popup layers. Leave ordinary
        // window paint in place so those layers are composed there only once.
        registration.cached &= !registration.exported;
        Some(registration)
    }

    pub(crate) fn has_subtree_export(&self, root: WidgetId) -> bool {
        self.local_paint
            && self
                .registered
                .iter()
                .any(|(&owner, surface)| owner != root && surface.registration.exported)
    }

    pub(crate) fn set_paint_delegated(&mut self, delegated: bool) -> bool {
        let enabled = !delegated;
        if self.local_paint == enabled {
            return false;
        }
        self.local_paint = enabled;
        self.block_all_reuse();
        self.invalidate_residency();
        true
    }

    pub(crate) fn paint_delegated(&self) -> bool {
        !self.local_paint
    }

    pub(crate) fn tracks_embedded_paint(&self) -> bool {
        self.paint_delegated() && !self.registered.is_empty()
    }

    pub(crate) fn publish_embedded_paint_changes(
        &mut self,
        observations: Vec<(WidgetId, Option<Vec<SurfaceGeometry>>, bool)>,
    ) {
        for (owner, geometry, dirty) in observations {
            let surface = self.registered.get_mut(&owner).expect("registered surface");
            let geometry_changed = geometry != surface.source_geometry;
            let blocked = self.blocked.contains(&owner);
            let unknown = geometry.is_none();
            surface.invalidate_embedded_paint(
                owner,
                self.all_blocked,
                blocked,
                dirty,
                unknown,
                geometry_changed,
            );
            surface.source_geometry = geometry;
        }
    }

    pub(crate) fn begin_embedded_observation(&mut self) {
        debug_assert!(self.observed_surface_path.is_empty());
        for surface in self.registered.values_mut() {
            let observation = &mut surface.source_observation;
            observation.geometry.clear();
            observation.seen = false;
            observation.dirty = false;
            observation.animated = false;
        }
    }

    pub(crate) fn observe_embedded_widget(
        &mut self,
        widget: &dyn crate::Widget,
        geometry: SurfaceGeometry,
        ancestor_dirty: bool,
        dirty: bool,
    ) -> bool {
        let id = geometry.id;
        let registered = self.registered.contains_key(&id);
        if registered {
            self.observed_surface_path.push(id);
        }
        if !self.observed_surface_path.is_empty() {
            let animated = widget.needs_frame();
            for owner in &self.observed_surface_path {
                let observation = &mut self
                    .registered
                    .get_mut(owner)
                    .expect("registered surface")
                    .source_observation;
                let mut geometry = geometry;
                if *owner == id {
                    observation.seen = true;
                    observation.dirty |= ancestor_dirty;
                    geometry.parent = None;
                }
                observation.geometry.push(geometry);
                observation.dirty |= dirty;
                observation.animated |= animated;
            }
        }
        registered
    }

    pub(crate) fn leave_embedded_surface(&mut self, owner: WidgetId) {
        let entered = self.observed_surface_path.pop();
        debug_assert_eq!(entered, Some(owner));
    }

    pub(crate) fn publish_embedded_observation(&mut self) {
        debug_assert!(self.observed_surface_path.is_empty());
        for (&owner, surface) in &mut self.registered {
            let observation = &mut surface.source_observation;
            let unknown = !observation.seen || observation.animated;
            let dirty = observation.dirty;
            let geometry_changed = if unknown {
                surface.source_geometry.is_some()
            } else {
                surface.source_geometry.as_ref() != Some(&observation.geometry)
            };
            log::debug!(target: "cell_ui_surface", "source geometry observed owner={owner:?} widgets={}", observation.geometry.len());
            if unknown {
                observation.geometry.clear();
                if let Some(mut previous) = surface.source_geometry.take() {
                    previous.clear();
                    observation.geometry = previous;
                }
            } else {
                let geometry = std::mem::take(&mut observation.geometry);
                observation.geometry = surface
                    .source_geometry
                    .replace(geometry)
                    .unwrap_or_default();
            }
            surface.invalidate_embedded_paint(
                owner,
                self.all_blocked,
                self.blocked.contains(&owner),
                dirty,
                unknown,
                geometry_changed,
            );
        }
    }

    pub(crate) fn import_registrations(
        &mut self,
        source: &Self,
        source_paint: &SharedUiMesh,
        source_geometry_current: Option<bool>,
        host_without_portals: bool,
    ) -> HashMap<WidgetId, SurfaceRegistration> {
        let mut registrations = HashMap::new();
        let paint = source_geometry_current
            .is_none()
            .then(|| Arc::downgrade(source_paint));
        for owner in source.owners() {
            let Some(registration) = source.registration(owner) else {
                continue;
            };
            // A source scene may also be submitted independently. Its embedded
            // paint uses this host's atlas and clip, so give it a separate output.
            let surface = self.imports.entry(registration.image).or_insert_with(|| {
                Surface::new(SurfaceRegistration {
                    image: ExternalImageId::new(),
                    ..registration
                })
            });
            surface.registration.cached = registration.cached;
            surface.registration.exported = registration.exported;
            surface.registration.embedded_geometry_current = source_geometry_current == Some(true)
                && host_without_portals
                && source.registered[&owner].source_geometry.is_some();
            let changed = if let Some(paint) = &paint {
                !surface
                    .embedded_paint
                    .as_ref()
                    .is_some_and(|previous| previous.ptr_eq(paint))
            } else {
                let revision = source.registered[&owner].paint_revision;
                let changed = surface.embedded_revision != Some(revision)
                    || source_geometry_current == Some(false)
                    || source.all_blocked
                    || source.blocked.contains(&owner);
                surface.embedded_revision = Some(revision);
                changed
            };
            if changed {
                self.blocked.insert(owner);
            }
            surface.embedded_paint.clone_from(&paint);
            if paint.is_some() {
                surface.embedded_revision = None;
            }
            registrations.insert(owner, surface.registration);
        }
        registrations
    }

    fn surface(&self, owner: WidgetId, image: ExternalImageId) -> Option<&Surface> {
        self.registered
            .get(&owner)
            .filter(|surface| surface.registration.image == image)
            .or_else(|| {
                self.imports
                    .values()
                    .find(|surface| surface.registration.image == image)
            })
    }

    fn surface_mut(&mut self, owner: WidgetId, image: ExternalImageId) -> Option<&mut Surface> {
        self.registered
            .get_mut(&owner)
            .filter(|surface| surface.registration.image == image)
            .or_else(|| {
                self.imports
                    .values_mut()
                    .find(|surface| surface.registration.image == image)
            })
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) -> bool {
        if self.enabled == enabled {
            return false;
        }
        self.enabled = enabled;
        self.invalidate_residency();
        true
    }

    pub(crate) fn set_pixel_scale(&mut self, scale: f32) -> bool {
        if !scale.is_finite() || scale <= 0.0 || self.pixel_scale == Some(scale) {
            return false;
        }
        self.pixel_scale = Some(scale);
        true
    }

    pub(crate) fn pixel_scale(&self, default: f32) -> f32 {
        self.pixel_scale.unwrap_or(default)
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
        let (owner, sampled) = (plan.owner, plan.sampled);
        let Some(surface) = self.surface_mut(owner, image) else {
            return false;
        };
        if surface.generation != generation || surface.ready == ready {
            return false;
        }
        surface.ready = ready;
        surface.sample_in_window && sampled != ready
    }

    pub(crate) fn invalidate_residency(&mut self) -> bool {
        for surface in self
            .registered
            .values_mut()
            .chain(self.imports.values_mut())
        {
            surface.ready = false;
        }
        self.visible.iter().any(|plan| plan.sampled)
    }

    pub(crate) fn plans(&self) -> &[UiSurfacePlan] {
        &self.visible
    }

    pub(crate) fn set_root_export_base(&mut self, mesh: Option<UiMesh>) {
        self.root_export_base = mesh;
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn capture_root_export(
        &mut self,
        owner: WidgetId,
        viewport: Rect,
        dpr: f32,
        mesh: &UiMesh,
        overlays: Option<&UiMesh>,
        font: TextureVersion,
        images: TextureVersion,
        resource_revision: u64,
    ) {
        let Some(mut registration) = self.local_registration(owner).filter(|r| r.exported) else {
            return;
        };
        if let Some(index) = self
            .visible
            .iter()
            .position(|plan| plan.image == registration.image)
        {
            let plan = self.visible.remove(index);
            self.previous.insert(plan.image, plan);
        }
        registration.cached = false;
        if self.can_capture(registration, viewport, viewport, dpr) {
            let mut candidate = self.root_export_base.as_ref().and_then(|base| {
                let mut mesh = base.clone();
                renderer::rebase_mesh(&mut mesh, font, Some(images)).ok()?;
                Some(mesh)
            });
            if let Some(candidate) = &mut candidate
                && let Some(overlays) = overlays
            {
                candidate.append(overlays);
            }
            let final_mesh = candidate.unwrap_or_else(|| {
                let mut combined = mesh.clone();
                if let Some(overlays) = overlays {
                    combined.append(overlays);
                }
                combined
            });
            self.capture(
                registration,
                SurfacePlacement {
                    bounds: viewport,
                    viewport,
                    clip: Some(viewport),
                    dpr,
                    paint_bounds: None,
                },
                Vec::new(),
                final_mesh,
                font,
                images,
                resource_revision,
                true,
            );
        }
    }

    pub(crate) fn fallbacks(&self) -> &[UiSurfaceFallback] {
        &self.fallbacks
    }

    pub(crate) fn has_boundaries(&self) -> bool {
        !self.imports.is_empty()
            || self
                .owners()
                .any(|owner| self.local_registration(owner).is_some())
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
            .extend(self.visible.drain(..).map(|plan| (plan.image, plan)));
        self.fallbacks.clear();
    }

    pub(crate) fn finish_frame(&mut self, font: TextureVersion, images: TextureVersion) {
        self.blocked.clear();
        self.all_blocked = false;
        for (_, plan) in std::mem::take(&mut self.previous) {
            if let Some(surface) = self.surface_mut(plan.owner, plan.image) {
                surface.ready = false;
            }
        }
        self.imports.retain(|_, surface| {
            self.visible
                .iter()
                .any(|plan| plan.image == surface.registration.image)
        });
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
        resource_revision: u64,
    ) -> bool {
        self.visible.iter().any(|plan| {
            renderer::validate_mesh(&plan.mesh, font, Some(images)).is_err()
                || self
                    .surface(plan.owner, plan.image)
                    .is_some_and(|surface| surface.resource_revision != resource_revision)
        })
    }

    pub(crate) fn fallback(&mut self, owner: WidgetId, reason: UiSurfaceFallbackReason) {
        self.fallbacks.push(UiSurfaceFallback { owner, reason });
    }

    pub(crate) fn can_capture(
        &mut self,
        registration: SurfaceRegistration,
        bounds: Rect,
        viewport: Rect,
        dpr: f32,
    ) -> bool {
        let owner = registration.owner;
        if self
            .visible
            .iter()
            .any(|plan| plan.image == registration.image)
        {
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
        registration: SurfaceRegistration,
        placement: SurfacePlacement,
        geometry: Option<&[SurfaceGeometry]>,
        font: TextureVersion,
        images: TextureVersion,
        resource_revision: u64,
    ) -> Option<(ExternalImageId, Rect)> {
        let owner = registration.owner;
        let previous = self.previous.get(&registration.image)?;
        let surface = self.surface(owner, registration.image)?;
        let reason = if self.all_blocked {
            Some("global invalidation")
        } else if self.blocked.contains(&owner) {
            Some("paint invalidation")
        } else if !surface.ready {
            Some("waiting for residency")
        } else if !surface
            .placement
            .is_some_and(|prior| prior.matches(placement))
        {
            Some("surface placement")
        } else if geometry.is_some_and(|geometry| surface.geometry != geometry) {
            Some("child placement")
        } else if renderer::validate_mesh(&previous.mesh, font, Some(images)).is_err() {
            Some("atlas coordinates")
        } else if surface.resource_revision != resource_revision {
            Some("resource revision")
        } else {
            None
        };
        if let Some(reason) = reason {
            if reason == "surface placement" {
                log::debug!(target: "cell_ui_surface", "placement changed owner={owner:?} before={:?} after={placement:?}", surface.placement);
            }
            log::debug!(target: "cell_ui_surface", "reuse deferred owner={owner:?} reason={reason}");
            return None;
        }
        // Parents must encounter their descendants every composition so the
        // host retains and validates the exact dependency generations.
        if surface.contains_surfaces || !registration.cached {
            return None;
        }
        let mut plan = self
            .previous
            .remove(&registration.image)
            .expect("reusable plan");
        let quad = (plan.image, plan.rect);
        plan.sampled = false;
        self.visible.push(plan);
        log::debug!(target: "cell_ui_surface", "reuse paint owner={owner:?} geometry_walk={}", geometry.is_some());
        Some(quad)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn capture(
        &mut self,
        registration: SurfaceRegistration,
        placement: SurfacePlacement,
        geometry: Vec<SurfaceGeometry>,
        mut mesh: UiMesh,
        font: TextureVersion,
        images: TextureVersion,
        resource_revision: u64,
        contains_surfaces: bool,
    ) -> Option<(ExternalImageId, Rect, bool)> {
        use UiSurfaceFallbackReason::*;
        let owner = registration.owner;
        if mesh.is_empty() && !registration.exported {
            return None;
        }
        if self.visible.len() >= MAX_VISIBLE_SURFACES {
            self.fallback(owner, CaptureBudget);
            return None;
        }
        if mesh.vertices.len()
            + mesh.indices.len()
            + mesh.glyphs.len()
            + mesh.surfaces.len()
            + mesh.border_beams.len()
            > MAX_CAPTURE_ELEMENTS
        {
            self.fallback(owner, CaptureBudget);
            return None;
        }
        if !mesh.backdrop_requests.is_empty() {
            self.fallback(owner, BackdropSampling);
            return None;
        }
        // Ancestor surfaces containing a live interactive canvas (Blueprint / UI Editor)
        // defer whole-window caching to the GPU retained UI layer so outer chrome stays cached
        // without double-baking the window on every canvas frame.
        if mesh.draw_ranges.iter().any(|range| range.live) {
            self.fallback(owner, ExternalImage);
            return None;
        }
        let mut dependencies = Vec::new();
        for source in &mesh.paint_images {
            match source {
                PaintImage::External(image) => {
                    let Some(plan) = self.visible.iter().find(|plan| plan.image == *image) else {
                        self.fallback(owner, ExternalImage);
                        return None;
                    };
                    dependencies.push(UiSurfaceDependency {
                        image: *image,
                        generation: plan.generation,
                    });
                }
                PaintImage::Vector(_) | PaintImage::Raster { .. } => {}
            }
        }

        let capture = capture_rect(&mesh, placement.bounds, placement.viewport, placement.dpr);
        let (rect, logical_size, physical_size) = match capture {
            Ok(Some(capture)) => capture,
            Ok(None) => return None,
            Err(reason) => {
                self.fallback(owner, reason);
                return None;
            }
        };
        localize(&mut mesh, rect.min, logical_size);

        let previous = self.previous.remove(&registration.image);
        let surface = self
            .surface_mut(owner, registration.image)
            .expect("registered surface");
        let same_dpr = surface
            .placement
            .is_some_and(|prior| prior.dpr == placement.dpr);
        surface.placement = Some(placement);
        surface.geometry = geometry;
        surface.resource_revision = resource_revision;
        surface.contains_surfaces = contains_surfaces;
        surface.sample_in_window = registration.cached;
        let previous_mesh = previous
            .as_ref()
            .filter(|plan| {
                same_dpr
                    && plan.dependencies == dependencies
                    && plan.logical_size == logical_size
                    && plan.physical_size == physical_size
                    && renderer::validate_mesh(&plan.mesh, font, Some(images)).is_ok()
            })
            .map(|plan| &plan.mesh);
        let same_paint =
            previous_mesh.filter(|previous| paint_matches(previous, &mesh, font, images));
        let mesh = if let Some(previous) = same_paint {
            if renderer::mesh_sampling_current(previous, font, Some(images)) {
                Arc::clone(previous)
            } else {
                Arc::new(mesh)
            }
        } else {
            let cause = if surface.generation == 0 {
                "first_paint"
            } else if !same_dpr {
                "density"
            } else if let Some(previous) = &previous {
                if previous.logical_size != logical_size || previous.physical_size != physical_size
                {
                    "extent"
                } else if previous.dependencies != dependencies {
                    "dependencies"
                } else if renderer::validate_mesh(&previous.mesh, font, Some(images)).is_err() {
                    "atlas_content"
                } else {
                    "paint"
                }
            } else {
                "visibility"
            };
            surface.ready = false;
            surface.generation = surface
                .generation
                .checked_add(1)
                .expect("UI surface generations exhausted");
            log::debug!(target: "cell_ui_surface",
                "dirty owner={owner:?} generation={} reason={cause}", surface.generation);
            Arc::new(mesh)
        };
        let ready = surface.ready;
        let generation = surface.generation;
        self.visible.push(UiSurfacePlan {
            owner,
            image: registration.image,
            generation,
            rect,
            logical_size,
            physical_size,
            mesh,
            dependencies,
            exported: registration.exported,
            sampled: false,
        });
        Some((registration.image, rect, ready))
    }

    pub(crate) fn mark_sampled(&mut self, image: ExternalImageId) {
        if let Some(plan) = self.visible.last_mut()
            && plan.image == image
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
        && previous.surfaces == current.surfaces
        && previous.border_beams == current.border_beams
        && previous.effect_params == current.effect_params
        && previous.transform_slots == current.transform_slots
        && previous.vertex_transform_ids == current.vertex_transform_ids
        && previous.glyph_transform_ids == current.glyph_transform_ids
        && previous.surface_transform_ids == current.surface_transform_ids
        && previous.draw_ranges == current.draw_ranges
        && paint_images_match(&previous.paint_images, &current.paint_images)
}

fn paint_images_match(previous: &[PaintImage], current: &[PaintImage]) -> bool {
    previous.len() == current.len()
        && previous
            .iter()
            .zip(current)
            .all(|(left, right)| match (left, right) {
                (PaintImage::External(a), PaintImage::External(b)) => a == b,
                (PaintImage::Vector(a), PaintImage::Vector(b)) => Arc::ptr_eq(a, b),
                (
                    PaintImage::Raster {
                        pixels: a,
                        width: aw,
                        height: ah,
                    },
                    PaintImage::Raster {
                        pixels: b,
                        width: bw,
                        height: bh,
                    },
                ) => aw == bw && ah == bh && Arc::ptr_eq(a, b),
                _ => false,
            })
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

fn surface_bounds(entry: &cell_graphics::surface_gpu::SurfaceDrawEntry) -> Option<Rect> {
    let [cx, cy, hw, hh] = entry.instance.rect;
    let pad = entry.instance.expansion_margin().max(0.0);
    let bounds = Rect::from_min_max(
        Vec2::new(cx - hw.abs() - pad, cy - hh.abs() - pad),
        Vec2::new(cx + hw.abs() + pad, cy + hh.abs() + pad),
    );
    match entry.clip_rect {
        Some(clip) => intersection(
            bounds,
            Rect::from_min_max(Vec2::new(clip[0], clip[1]), Vec2::new(clip[2], clip[3])),
        ),
        None => Some(bounds),
    }
}

fn border_beam_bounds(beam: &cell_graphics::surface_gpu::BorderBeamInstance) -> Option<Rect> {
    let [cx, cy, hw, hh] = beam.rect;
    let pad = beam.params[0].abs() + 8.0;
    let bounds = Rect::from_min_max(
        Vec2::new(cx - hw.abs() - pad, cy - hh.abs() - pad),
        Vec2::new(cx + hw.abs() + pad, cy + hh.abs() + pad),
    );
    if beam.clip_rect[2] >= beam.clip_rect[0] && beam.clip_rect[3] >= beam.clip_rect[1] {
        intersection(
            bounds,
            Rect::from_min_max(
                Vec2::new(beam.clip_rect[0], beam.clip_rect[1]),
                Vec2::new(beam.clip_rect[2], beam.clip_rect[3]),
            ),
        )
    } else {
        Some(bounds)
    }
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
        || mesh
            .surfaces
            .iter()
            .any(|s| !s.instance.rect.iter().all(|v| v.is_finite()))
        || mesh
            .border_beams
            .iter()
            .any(|b| !b.rect.iter().all(|v| v.is_finite()))
    {
        return Err(InvalidGeometry);
    }
    let mut extent = intersection(bounds, viewport);
    // Include visible strokes and shadow outside the container's layout box.
    // The paint already includes the original ancestor and descendant clips.
    for indices in mesh.indices.as_chunks::<3>().0 {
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
    for surface in &mesh.surfaces {
        extend_bounds(&mut extent, surface_bounds(surface), viewport);
    }
    for beam in &mesh.border_beams {
        extend_bounds(&mut extent, border_beam_bounds(beam), viewport);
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
    for slot in &mut mesh.transform_slots {
        slot.origin[0] -= origin.x;
        slot.origin[1] -= origin.y;
    }
    let mut interpolated_clips = false;
    for indices in mesh.indices.as_chunks::<3>().0 {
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
            interpolated_clips = true;
            break;
        }
    }
    if interpolated_clips {
        // Interpolated clip planes cannot be clamped vertex by vertex.
        // Keep them in local coordinates and let the target bound the draw.
        for vertex in &mut mesh.vertices {
            vertex.clip_min -= origin;
            vertex.clip_max -= origin;
        }
    } else {
        for vertex in &mut mesh.vertices {
            vertex.clip_min = max_point(vertex.clip_min - origin, Vec2::ZERO);
            vertex.clip_max = min_point(vertex.clip_max - origin, size);
        }
    }
    localize_glyphs(&mut mesh.glyphs, origin, size);
    localize_surfaces(&mut mesh.surfaces, origin, size);
    localize_border_beams(&mut mesh.border_beams, origin, size);
}

fn localize_glyphs(glyphs: &mut [GlyphQuad], origin: Vec2, size: Vec2) {
    for glyph in glyphs {
        glyph.min -= origin;
        glyph.max -= origin;
        glyph.clip_min = max_point(glyph.clip_min - origin, Vec2::ZERO);
        glyph.clip_max = min_point(glyph.clip_max - origin, size);
    }
}

fn localize_surfaces(
    surfaces: &mut [cell_graphics::surface_gpu::SurfaceDrawEntry],
    origin: Vec2,
    size: Vec2,
) {
    for entry in surfaces {
        entry.instance.translate(-origin.x, -origin.y);
        if let Some(clip) = &mut entry.clip_rect {
            let min = max_point(Vec2::new(clip[0], clip[1]) - origin, Vec2::ZERO);
            let max = min_point(Vec2::new(clip[2], clip[3]) - origin, size);
            *clip = [min.x, min.y, max.x, max.y];
        }
    }
}

fn localize_border_beams(
    beams: &mut [cell_graphics::surface_gpu::BorderBeamInstance],
    origin: Vec2,
    size: Vec2,
) {
    for beam in beams {
        beam.translate(-origin.x, -origin.y);
        if beam.clip_rect[2] >= beam.clip_rect[0] && beam.clip_rect[3] >= beam.clip_rect[1] {
            let min = max_point(
                Vec2::new(beam.clip_rect[0], beam.clip_rect[1]) - origin,
                Vec2::ZERO,
            );
            let max = min_point(
                Vec2::new(beam.clip_rect[2], beam.clip_rect[3]) - origin,
                size,
            );
            beam.clip_rect = [min.x, min.y, max.x, max.y];
        }
    }
}

#[cfg(test)]
mod tests;
