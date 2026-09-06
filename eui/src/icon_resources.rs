//! Icon preparation lives before Renderer borrows the image atlas.
use crate::{ImageHandle, LayoutParticipation, OverlayKind, UiTextureAtlas, Widget};
use cell_icons::{ColorMode, IconRef, IconRegistry, RasterKey};
use math::{Rect, Vec2};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    rc::{Rc, Weak},
};
use uuid::Uuid;

pub type SharedIconRegistry = Rc<RefCell<IconRegistry>>;
pub type SharedIconResources = Rc<RefCell<IconResourceContext>>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct IconRequest {
    icon: IconRef,
    width: u32,
    height: u32,
    logical_size: u16,
}
impl IconRequest {
    fn new(icon: &IconRef, rect: Rect, dpr: f32) -> Self {
        Self {
            icon: icon.clone(),
            width: (rect.width() * dpr).ceil() as u32,
            height: (rect.height() * dpr).ceil() as u32,
            logical_size: rect.width().max(rect.height()).round().clamp(1.0, 512.0) as u16,
        }
    }
}

/// A widget only declares its own drawing. Scene visits active children once.
pub struct IconRequestCollector {
    requests: Vec<IconRequest>,
    seen: HashSet<IconRequest>,
    clip: Rect,
    dpr: f32,
}
impl IconRequestCollector {
    pub fn new(viewport: Rect, dpr: f32) -> Self {
        Self {
            requests: Vec::new(),
            seen: HashSet::new(),
            clip: viewport,
            dpr: if dpr.is_finite() && dpr > 0.0 {
                dpr
            } else {
                1.0
            },
        }
    }
    pub fn len(&self) -> usize {
        self.requests.len()
    }
    pub fn is_empty(&self) -> bool {
        self.requests.is_empty()
    }
    pub fn clip(&self) -> Rect {
        self.clip
    }
    pub fn request(&mut self, icon: &IconRef, rect: Rect) {
        if self.clip.width() <= 0.0
            || self.clip.height() <= 0.0
            || rect.width() <= 0.0
            || rect.height() <= 0.0
            || !rect.width().is_finite()
            || !rect.height().is_finite()
            || rect.max.x <= self.clip.min.x
            || rect.min.x >= self.clip.max.x
            || rect.max.y <= self.clip.min.y
            || rect.min.y >= self.clip.max.y
        {
            return;
        }
        let request = IconRequest::new(icon, rect, self.dpr);
        if self.seen.len() < 4096 && self.seen.insert(request.clone()) {
            self.requests.push(request);
        }
    }
    pub(crate) fn collect(root: &dyn Widget, viewport: Rect, dpr: f32) -> Self {
        fn walk(
            widget: &dyn Widget,
            viewport: Rect,
            translation: Vec2,
            c: &mut IconRequestCollector,
        ) {
            if !widget.visibility().is_visible() {
                return;
            }
            let inherited = c.clip;
            let descriptor = widget.overlay_descriptor();
            // Match Scene's viewport-based Modal/Drawer/Message arrangement.
            // Other portals and drag previews retain their ancestor translation.
            let fixed = descriptor.is_some_and(|d| {
                matches!(
                    d.kind,
                    OverlayKind::Modal
                        | OverlayKind::Drawer
                        | OverlayKind::CustomModal
                        | OverlayKind::Message
                        | OverlayKind::CustomMessage
                )
            });
            let translation = if fixed { Vec2::ZERO } else { translation };
            if descriptor.is_some() {
                c.clip = Rect::from_min_max(viewport.min - translation, viewport.max - translation);
            }
            widget.collect_icon_requests(c);
            // A non-portal owner still paints its normal children in the base
            // tree; its detached preview must not erase their inherited clip.
            let own_clip = if fixed || descriptor.is_some_and(|d| d.portal) {
                c.clip
            } else {
                inherited
            };
            let child_clip = widget
                .hit_test_children_clip()
                .map(|r| intersect(own_clip, r))
                .unwrap_or(own_clip);
            // Retained child bounds stay in source coordinates while scrolling
            // and Drawer motion translate the emitted mesh. Match Renderer::
            // render_translated_clipped by moving the clip back into that space.
            let children_translation = widget.children_translation();
            let child_clip = Rect::from_min_max(
                child_clip.min - children_translation,
                child_clip.max - children_translation,
            );
            widget.visit_children(&mut |child| {
                let child_translation =
                    if child.layout_participation() == LayoutParticipation::Overlay {
                        c.clip = own_clip;
                        translation
                    } else {
                        c.clip = child_clip;
                        translation + children_translation
                    };
                walk(child, viewport, child_translation, c);
            });
            c.clip = inherited;
        }
        let mut c = Self::new(viewport, dpr);
        walk(root, viewport, Vec2::ZERO, &mut c);
        c
    }
}
fn intersect(a: Rect, b: Rect) -> Rect {
    let min = math::Vec2::new(a.min.x.max(b.min.x), a.min.y.max(b.min.y));
    Rect::from_min_max(
        min,
        math::Vec2::new(
            a.max.x.min(b.max.x).max(min.x),
            a.max.y.min(b.max.y).max(min.y),
        ),
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IconPaintStamp {
    context: Uuid,
    source: u64,
    bindings: u64,
    dpr: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Binding {
    handle: ImageHandle,
    mode: ColorMode,
}
#[derive(Default)]
pub struct PreparedIconFrame {
    pub(crate) stamp: IconPaintStamp,
    entries: HashMap<IconRequest, Binding>,
    dpr: f32,
}
impl PreparedIconFrame {
    pub(crate) fn lookup(&self, icon: &IconRef, rect: Rect) -> Option<(ImageHandle, ColorMode)> {
        self.entries
            .get(&IconRequest::new(icon, rect, self.dpr))
            .map(|b| (b.handle, b.mode))
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct IconResourceStats {
    /// Atlas domains retained after the most recent preparation or cleanup.
    pub atlas_domains: usize,
    pub bindings: usize,
    pub atlas_bytes: usize,
    pub failures: usize,
    pub pending: usize,
}
#[derive(Default)]
struct AtlasBindings {
    lifetime: Weak<()>,
    entries: HashMap<RasterKey, Binding>,
    bytes: usize,
    failed: HashSet<IconRequest>,
    source_revision: u64,
    limits_revision: u64,
}

/// Shared per resource domain; bindings remain separate for each atlas identity.
pub struct IconResourceContext {
    registry: SharedIconRegistry,
    id: Uuid,
    atlases: HashMap<Uuid, AtlasBindings>,
    revision: u64,
    max_atlas_bytes: usize,
    max_prepares_per_frame: usize,
    diagnostics: VecDeque<String>,
    stats: IconResourceStats,
}
impl IconResourceContext {
    pub fn new(registry: SharedIconRegistry) -> Self {
        Self {
            registry,
            id: Uuid::new_v4(),
            atlases: HashMap::new(),
            revision: 0,
            max_atlas_bytes: 16 * 1024 * 1024,
            max_prepares_per_frame: 64,
            diagnostics: VecDeque::new(),
            stats: IconResourceStats::default(),
        }
    }
    pub fn shared(registry: IconRegistry) -> SharedIconResources {
        Rc::new(RefCell::new(Self::new(Rc::new(RefCell::new(registry)))))
    }
    pub fn registry(&self) -> SharedIconRegistry {
        self.registry.clone()
    }
    pub fn stats(&self) -> IconResourceStats {
        self.stats
    }
    pub fn diagnostics(&self) -> impl Iterator<Item = &str> {
        self.diagnostics.iter().map(String::as_str)
    }
    /// Releases only metadata whose owning atlas has been dropped. Preparation
    /// also performs this sweep, so repeated window creation stays bounded.
    /// Multiple scenes sharing a live atlas keep the same bindings.
    pub fn prune_retired_atlases(&mut self) -> usize {
        let before = self.atlases.len();
        self.atlases
            .retain(|_, domain| domain.lifetime.strong_count() != 0);
        if self.atlases.is_empty() {
            self.stats = IconResourceStats::default();
        } else {
            self.stats.atlas_domains = self.atlases.len();
        }
        before - self.atlases.len()
    }
    /// Set before first preparation. Existing allocations cannot be evicted by lowering this limit.
    pub fn set_atlas_budget(&mut self, bytes: usize) -> Result<(), String> {
        self.prune_retired_atlases();
        if self.atlases.values().any(|a| a.bytes > bytes) {
            return Err("existing icon allocations exceed budget".into());
        }
        self.max_atlas_bytes = bytes;
        self.revision += 1;
        for a in self.atlases.values_mut() {
            a.failed.clear();
        }
        Ok(())
    }
    pub fn set_prepare_limit(&mut self, count: usize) {
        self.max_prepares_per_frame = count.max(1);
    }
    pub(crate) fn stamp(&self, dpr: f32) -> IconPaintStamp {
        IconPaintStamp {
            context: self.id,
            source: self.registry.borrow().revision(),
            bindings: self.revision,
            dpr: dpr.to_bits(),
        }
    }
    pub(crate) fn prepare(
        &mut self,
        c: &IconRequestCollector,
        atlas: &mut UiTextureAtlas,
    ) -> (PreparedIconFrame, bool) {
        self.prune_retired_atlases();
        let owner = atlas.texture_version().identity;
        let source_revision = self.registry.borrow().revision();
        let domain = self.atlases.entry(owner).or_insert_with(|| AtlasBindings {
            lifetime: atlas.lifetime(),
            ..AtlasBindings::default()
        });
        let limits_revision = atlas.limits_revision();
        if domain.source_revision != source_revision || domain.limits_revision != limits_revision {
            domain.failed.clear();
            domain.source_revision = source_revision;
            domain.limits_revision = limits_revision;
        }
        let mut entries = HashMap::new();
        let mut pending = 0;
        let mut prepared = 0;
        for request in &c.requests {
            if domain.failed.contains(request) {
                continue;
            }
            let result = self.registry.borrow().raster_key(
                &request.icon,
                request.width,
                request.height,
                request.logical_size,
            );
            let result = match result {
                Ok(key) => {
                    if let Some(binding) = domain.entries.get(&key) {
                        entries.insert(request.clone(), *binding);
                        continue;
                    }
                    if prepared >= self.max_prepares_per_frame {
                        pending += 1;
                        continue;
                    }
                    prepared += 1;
                    let bytes = (key.width as usize + 2) * (key.height as usize + 2) * 4;
                    if domain.bytes.saturating_add(bytes) > self.max_atlas_bytes {
                        Err("icon atlas budget exceeded".into())
                    } else {
                        self.registry
                            .borrow_mut()
                            .prepare_raster(
                                &request.icon,
                                request.width,
                                request.height,
                                request.logical_size,
                            )
                            .map_err(|e| e.to_string())
                            .and_then(|raster| {
                                atlas
                                    .try_insert_icon_rgba8(key.width, key.height, &raster.pixels)
                                    .map_err(|e| e.to_string())
                            })
                            .map(|handle| {
                                let binding = Binding {
                                    handle,
                                    mode: key.color_mode,
                                };
                                domain.entries.insert(key, binding);
                                domain.bytes += bytes;
                                self.revision += 1;
                                binding
                            })
                    }
                }
                Err(e) => Err(e.to_string()),
            };
            match result {
                Ok(binding) => {
                    entries.insert(request.clone(), binding);
                }
                Err(error) => {
                    if domain.failed.len() < 4096 {
                        domain.failed.insert(request.clone());
                    }
                    if self.diagnostics.len() == 128 {
                        self.diagnostics.pop_front();
                    }
                    self.diagnostics
                        .push_back(format!("{}: {error}", request.icon));
                }
            }
        }
        self.stats = IconResourceStats {
            bindings: domain.entries.len(),
            atlas_bytes: domain.bytes,
            failures: domain.failed.len(),
            pending,
            atlas_domains: self.atlases.len(),
        };
        (
            PreparedIconFrame {
                stamp: self.stamp(c.dpr),
                entries,
                dpr: c.dpr,
            },
            pending != 0,
        )
    }
}
