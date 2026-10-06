//! Layout/paint/accessibility boundary for an independently driven UI scene.
//! No child Widgets are inserted into the parent's WidgetIndex or author tree.
use crate::runtime_instance::RuntimeInputLease;
use eui::{
    EventContext, LayoutConstraints, LayoutSupport, Renderer, SemanticsAction, SemanticsNode,
    SemanticsRole, SharedUiMesh, UiEvent, UiEventKind, UiFocusEventKind, Widget, WidgetId,
    WidgetRef, WidgetSemantics, WidgetUpdate,
};
use math::{Rect, Vec2};
use std::{
    any::Any,
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    rc::Rc,
};

const MAX_SEMANTICS_NODES: usize = 20_000;
const MAX_PENDING_INTENTS: usize = 64;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiResourceProxyLease {
    /// Host-minted namespace contains the complete run/owner identity.
    pub namespace: WidgetId,
    pub mount_generation: u64,
    pub input: RuntimeInputLease,
}
#[derive(Clone, Debug)]
pub enum UiResourceProxyIntentKind {
    Semantics {
        target: WidgetId,
        action: SemanticsAction,
    },
    Focus(bool),
}
#[derive(Clone, Debug)]
pub struct UiResourceProxyIntent {
    pub lease: UiResourceProxyLease,
    pub geometry_generation: u64,
    pub kind: UiResourceProxyIntentKind,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiResourceProxyGeometry {
    pub bounds: Rect,
    pub generation: u64,
}
struct State {
    bounds: Rect,
    widget: Option<WidgetId>,
    display: Option<(Rect, Rect, bool, bool)>,
    geometry_generation: u64,
    preferred: Vec2,
    mesh: Option<SharedUiMesh>,
    semantics: Option<SemanticsNode>,
    lease: Option<UiResourceProxyLease>,
    revision: u64,
    targets: BTreeMap<WidgetId, WidgetId>,
    intents: VecDeque<UiResourceProxyIntent>,
}
/// Shared projection only: Driver/UiScene ownership remains with the Host.
#[derive(Clone)]
pub struct UiResourceProxyView(Rc<RefCell<State>>);
impl Default for UiResourceProxyView {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(State {
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            widget: None,
            display: None,
            geometry_generation: 1,
            preferred: Vec2::ZERO,
            mesh: None,
            semantics: None,
            lease: None,
            revision: 0,
            targets: BTreeMap::new(),
            intents: VecDeque::new(),
        })))
    }
}
impl UiResourceProxyView {
    pub fn update_display_geometry(&self, display: Option<(Rect, Rect, bool, bool)>) -> bool {
        let mut s = self.0.borrow_mut();
        if s.display == display {
            return false;
        }
        s.display = display;
        s.geometry_generation = s.geometry_generation.wrapping_add(1);
        s.targets.clear();
        s.intents.clear();
        true
    }
    pub fn widget_id(&self) -> Option<WidgetId> {
        self.0.borrow().widget
    }
    pub fn geometry(&self) -> UiResourceProxyGeometry {
        let s = self.0.borrow();
        UiResourceProxyGeometry {
            bounds: s.bounds,
            generation: s.geometry_generation,
        }
    }
    pub fn publish(
        &self,
        lease: UiResourceProxyLease,
        preferred: Vec2,
        mesh: SharedUiMesh,
        semantics: Option<SemanticsNode>,
        revision: u64,
    ) -> Result<(), &'static str> {
        if !preferred.x.is_finite()
            || !preferred.y.is_finite()
            || preferred.x < 0.
            || preferred.y < 0.
        {
            return Err("invalid UI resource preferred size");
        }
        fn count(
            node: &SemanticsNode,
            total: &mut usize,
            depth: usize,
        ) -> Result<(), &'static str> {
            *total += 1;
            if *total > MAX_SEMANTICS_NODES || depth > 256 {
                return Err("UI resource semantics budget exceeded");
            }
            for child in &node.children {
                count(child, total, depth + 1)?;
            }
            Ok(())
        }
        if let Some(node) = &semantics {
            count(node, &mut 0, 0)?;
        }
        let mut s = self.0.borrow_mut();
        if !s.lease.is_some_and(|old| {
            old.namespace == lease.namespace
                && old.mount_generation == lease.mount_generation
                && old.input.same_view_generation(lease.input)
        }) {
            s.intents.clear();
            s.targets.clear();
        }
        s.lease = Some(lease);
        s.preferred = preferred;
        s.mesh = Some(mesh);
        s.semantics = semantics;
        if s.revision != revision {
            s.revision = revision;
        }
        Ok(())
    }
    /// Retires AX targets and pending requests before the associated Owner closes.
    pub fn retire(&self) {
        let mut s = self.0.borrow_mut();
        s.lease = None;
        s.mesh = None;
        s.semantics = None;
        s.targets.clear();
        s.intents.clear();
        s.revision = s.revision.wrapping_add(1);
    }
    pub fn take_intents(&self) -> Vec<UiResourceProxyIntent> {
        self.0.borrow_mut().intents.drain(..).collect()
    }
    pub fn validates(&self, intent: &UiResourceProxyIntent) -> bool {
        let s = self.0.borrow();
        s.lease.is_some_and(|current| {
            current.namespace == intent.lease.namespace
                && current.mount_generation == intent.lease.mount_generation
                && current.input.same_view_generation(intent.lease.input)
        }) && s.geometry_generation == intent.geometry_generation
    }
    fn push(&self, kind: UiResourceProxyIntentKind) -> bool {
        let mut s = self.0.borrow_mut();
        let Some(lease) = s.lease else { return false };
        if s.intents.len() >= MAX_PENDING_INTENTS {
            return false;
        }
        let geometry_generation = s.geometry_generation;
        s.intents.push_back(UiResourceProxyIntent {
            lease,
            geometry_generation,
            kind,
        });
        true
    }
}
pub struct UiResourceProxy {
    id: WidgetId,
    view: UiResourceProxyView,
    painted: (u64, Option<UiResourceProxyLease>, u64),
}
impl UiResourceProxy {
    pub fn new_widget(view: UiResourceProxyView) -> WidgetRef {
        let id = WidgetId::new_v4();
        view.0.borrow_mut().widget = Some(id);
        Box::new(Self {
            id,
            view,
            painted: (u64::MAX, None, 0),
        })
    }
    fn stamp(&self) -> (u64, Option<UiResourceProxyLease>, u64) {
        let s = self.view.0.borrow();
        (s.revision, s.lease, s.geometry_generation)
    }
}
impl Widget for UiResourceProxy {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        self.view.0.borrow().preferred
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.preferred_size())
    }
    fn layout_support(&self) -> LayoutSupport {
        LayoutSupport::Slot
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange(Rect::from_min_max(origin, origin + size));
    }
    fn arrange(&mut self, rect: Rect) {
        let mut s = self.view.0.borrow_mut();
        if s.bounds != rect {
            s.bounds = rect;
            s.geometry_generation = s.geometry_generation.wrapping_add(1);
            s.targets.clear();
            s.intents.clear();
        }
    }
    fn bounds(&self) -> Rect {
        self.view.geometry().bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        let s = self.view.0.borrow();
        if let Some(mesh) = &s.mesh {
            let _ = renderer.draw_mesh_translated_clipped(mesh, s.bounds, s.bounds.min);
        }
    }
    fn is_dirty(&self) -> bool {
        self.painted != self.stamp()
    }
    fn mark_clean(&mut self) {
        self.painted = self.stamp();
    }
    fn is_focusable(&self) -> bool {
        self.view.0.borrow().lease.is_some()
    }
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Group,
            label: Some("UI 资源实例".into()),
            ..Default::default()
        }
    }
    fn semantics_children(&self) -> Vec<SemanticsNode> {
        let mut s = self.view.0.borrow_mut();
        let Some(lease) = s.lease else {
            return Vec::new();
        };
        let Some(mut node) = s.semantics.clone() else {
            return Vec::new();
        };
        s.targets.clear();
        fn proxy(
            node: &mut SemanticsNode,
            owner: WidgetId,
            lease: UiResourceProxyLease,
            generation: u64,
            offset: Vec2,
            targets: &mut BTreeMap<WidgetId, WidgetId>,
        ) {
            let original = node.id;
            let id = eui::virtual_semantics_id(
                owner,
                &format!(
                    "{}:{}:{}:{}",
                    lease.namespace, lease.mount_generation, generation, original
                ),
            );
            targets.insert(id, original);
            node.id = id;
            node.owner = owner;
            node.bounds = Rect::from_min_max(node.bounds.min + offset, node.bounds.max + offset);
            for child in &mut node.children {
                proxy(child, owner, lease, generation, offset, targets);
            }
        }
        let generation = s.geometry_generation;
        let offset = s.bounds.min;
        proxy(
            &mut node,
            self.id,
            lease,
            generation,
            offset,
            &mut s.targets,
        );
        vec![node]
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &SemanticsAction,
    ) -> Option<WidgetUpdate> {
        let original = self.view.0.borrow().targets.get(&target).copied()?;
        self.view
            .push(UiResourceProxyIntentKind::Semantics {
                target: original,
                action: action.clone(),
            })
            .then(WidgetUpdate::default)
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.current_target() != self.id {
            return;
        }
        if let UiEventKind::Focus(focus) = &event.kind {
            self.view.push(UiResourceProxyIntentKind::Focus(
                focus.kind == UiFocusEventKind::In,
            ));
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Author-only visual reference. It has no child scene, VM, input actions or
/// author mutation port. The surrounding real carrier remains the source node.
pub(crate) struct UiResourcePlaceholder {
    id: WidgetId,
    bounds: Rect,
    title: String,
    reference: String,
    theme: eui::Theme,
    dirty: bool,
}
impl UiResourcePlaceholder {
    pub(crate) fn new_widget(
        name: &str,
        asset: db::AssetId,
        pinned: Option<db::AssetRevisionId>,
    ) -> WidgetRef {
        Box::new(Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            title: if name.starts_with("resourceinstance-") {
                "UI 资源引用".into()
            } else {
                name.into()
            },
            reference: format!(
                "{}{}",
                asset,
                if pinned.is_some() {
                    " · 固定版本"
                } else {
                    " · 浮动引用"
                }
            ),
            theme: eui::Theme::default(),
            dirty: true,
        })
    }
}
impl Widget for UiResourcePlaceholder {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(160., 48.)
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.preferred_size())
    }
    fn layout_support(&self) -> LayoutSupport {
        LayoutSupport::Slot
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange(Rect::from_min_max(origin, origin + size));
    }
    fn arrange(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.theme = *theme;
        self.dirty = true;
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.push_clip(self.bounds);
        renderer.draw_rect(
            self.bounds,
            Some(self.theme.palette.field),
            Some(eui::StrokeStyle::new(self.theme.palette.border, 1.)),
        );
        renderer.draw_text(
            self.bounds.min + Vec2::new(8., 6.),
            &self.title,
            self.theme.palette.text,
            12.,
            Some((self.bounds.width() - 16.).max(0.)),
        );
        renderer.draw_text(
            self.bounds.min + Vec2::new(8., 25.),
            &self.reference,
            self.theme.palette.muted,
            10.,
            Some((self.bounds.width() - 16.).max(0.)),
        );
        renderer.pop_clip();
    }
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Group,
            label: Some(format!("{}，{}", self.title, self.reference)),
            read_only: true,
            ..Default::default()
        }
    }
    fn is_dirty(&self) -> bool {
        self.dirty
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
