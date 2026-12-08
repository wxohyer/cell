//! Layout/paint/accessibility boundary for an independently driven UI scene.
//! No child Widgets are inserted into the parent's WidgetIndex or author tree.
use super::runtime_instance::RuntimeInputLease;
use eui::{
    EventContext, LayoutConstraints, LayoutSupport, Renderer, SemanticsAction, SemanticsNode,
    SemanticsRole, SharedUiMesh, UiEvent, UiEventKind, UiFocusEventKind, Widget, WidgetId,
    WidgetRef, WidgetSemantics, WidgetSurface, WidgetUpdate,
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
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange(Rect::from_min_max(origin, origin + size));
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
    fn mark_clean(&mut self) {
        self.painted = self.stamp();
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
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.painted != self.stamp() {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: if self.view.0.borrow().lease.is_some() { eui::FocusPolicy::Strong } else { eui::FocusPolicy::None },
            layout_support: LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::BoundedSemanticsWidget for UiResourceProxy {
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
}

impl eui::WidgetSurface for UiResourceProxy {
    fn arrange(&mut self, rect: Rect) {
        let mut s = self.view.0.borrow_mut();
        if s.bounds != rect {
            s.bounds = rect;
            s.geometry_generation = s.geometry_generation.wrapping_add(1);
            s.targets.clear();
            s.intents.clear();
        }
    }
}
