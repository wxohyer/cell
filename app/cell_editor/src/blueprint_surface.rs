//! Read-only Blueprint canvas, hierarchy and inspector sharing transient selection.
use editor::{BlueprintEditor, BlueprintNode, NodeId, PinDirection};
use eui::{
    DeclarativeError, EventContext, PointerEventKind, Renderer, StrokeStyle, UiEvent, UiEventKind,
    UiEventPhase, Widget, WidgetDescriptor, WidgetFactoryRegistry, WidgetId,
};
use math::{Color32, Rect, Vec2};
use std::{cell::RefCell, rc::Rc, sync::Arc};

#[derive(Default)]
struct State {
    document: Option<Arc<BlueprintEditor>>,
    selected: Option<NodeId>,
    actions: Vec<Option<NodeId>>,
    status: String,
    epoch: u64,
}
#[derive(Clone, Default)]
pub struct BlueprintViews {
    state: Rc<RefCell<State>>,
}
impl BlueprintViews {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn canvas_widget(&self) -> eui::WidgetRef {
        Box::new(View::new(Kind::Canvas, self.state.clone()))
    }
    pub fn rebind_sidebars(&self, scene: &mut eui::UiScene, ids: &[WidgetId]) {
        for &id in ids {
            scene.with_widget_mut(id, |widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<View>() {
                    if !matches!(view.kind, Kind::Canvas) {
                        view.rebind(self.state.clone());
                    }
                }
            });
        }
    }
    pub fn register_factories(
        &self,
        registry: &mut WidgetFactoryRegistry,
    ) -> Result<(), DeclarativeError> {
        for (tag, kind) in [
            ("BlueprintCanvas", Kind::Canvas),
            ("BlueprintHierarchy", Kind::Hierarchy),
            ("BlueprintInspector", Kind::Inspector),
        ] {
            let state = self.state.clone();
            registry
                .register_composite_descriptor(WidgetDescriptor::custom(tag), move |_, _, _| {
                    Ok(Box::new(View::new(kind, state.clone())))
                })?;
            registry.register_layout_descriptor(
                tag,
                eui::WidgetLayoutDescriptor {
                    capability: eui::WidgetLayoutCapability::Slot,
                    ..Default::default()
                },
            )?;
        }
        Ok(())
    }
    pub fn sync(
        &self,
        document: Option<Arc<BlueprintEditor>>,
        selected: Option<NodeId>,
        status: String,
    ) {
        let mut s = self.state.borrow_mut();
        let same = match (&s.document, &document) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same && selected == s.selected && status == s.status {
            return;
        }
        if !same {
            s.actions.clear();
        }
        s.document = document;
        s.selected = selected;
        s.status = status;
        s.epoch = s.epoch.wrapping_add(1);
    }
    pub fn take_actions(&self) -> Vec<Option<NodeId>> {
        std::mem::take(&mut self.state.borrow_mut().actions)
    }
}
#[derive(Clone, Copy)]
enum Kind {
    Canvas,
    Hierarchy,
    Inspector,
}
struct View {
    id: WidgetId,
    bounds: Rect,
    kind: Kind,
    state: Rc<RefCell<State>>,
    painted: u64,
    dirty: bool,
    scroll: f32,
    pan: Vec2,
    zoom: f32,
    drag: Option<Vec2>,
}
impl View {
    fn new(kind: Kind, state: Rc<RefCell<State>>) -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            kind,
            state,
            painted: 0,
            dirty: true,
            scroll: 0.,
            pan: Vec2::ZERO,
            zoom: 1.,
            drag: None,
        }
    }
    fn rebind(&mut self, state: Rc<RefCell<State>>) {
        if Rc::ptr_eq(&self.state, &state) {
            return;
        }
        self.state.borrow_mut().actions.clear();
        state.borrow_mut().actions.clear();
        self.state = state;
        self.scroll = 0.;
        self.drag = None;
        self.dirty = true;
    }
    fn zoom_at(&mut self, point: Vec2, delta: f32, d: &BlueprintEditor) {
        let (old_origin, old_scale) = self.transform(d);
        self.zoom = (self.zoom * (delta * 0.002).exp()).clamp(0.1, 8.);
        let (new_origin, new_scale) = self.transform(d);
        self.pan += point - new_origin - (point - old_origin) * (new_scale / old_scale);
        self.dirty = true;
    }
    fn icons(&self, s: &State) -> Vec<(eui::IconRef, Rect, Color32)> {
        let mut icons = Vec::new();
        let p = self.bounds.min;
        if let Some(d) = &s.document {
            let (origin, scale) = self.transform(d);
            for (i, n) in d.nodes.iter().enumerate() {
                let (min, size) = match self.kind {
                    Kind::Canvas => (
                        self.node_rect(n, origin, scale).min + Vec2::new(8., 7.) * scale,
                        16. * scale,
                    ),
                    Kind::Hierarchy => {
                        let y = 42. + i as f32 * 28. - self.scroll;
                        if y < 39. || p.y + y > self.bounds.max.y {
                            continue;
                        }
                        (p + Vec2::new(14., y), 16.)
                    }
                    Kind::Inspector => {
                        if s.selected != Some(n.id) {
                            continue;
                        }
                        (p + Vec2::new(14., 48.), 16.)
                    }
                };
                icons.push((
                    node_icon(n.template),
                    Rect::from_min_max(min, min + Vec2::new(size, size)),
                    Color32::from_rgb(220, 229, 244),
                ));
            }
        }
        icons
    }
    fn transform(&self, d: &BlueprintEditor) -> (Vec2, f32) {
        let mut min = Vec2::new(f32::INFINITY, f32::INFINITY);
        let mut max = Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
        for n in &d.nodes {
            min.x = min.x.min(n.position.x);
            min.y = min.y.min(n.position.y);
            max.x = max.x.max(n.position.x + n.size.x);
            max.y = max.y.max(n.position.y + n.size.y);
        }
        if d.nodes.is_empty() {
            return (self.bounds.min + self.pan, self.zoom);
        }
        let size = self.bounds.max - self.bounds.min;
        let scale = ((size.x - 64.) / (max.x - min.x).max(1.))
            .min((size.y - 100.) / (max.y - min.y).max(1.))
            .clamp(0.05, 1.);
        (
            self.bounds.min + Vec2::new(32., 64.) - min * scale * self.zoom + self.pan,
            scale * self.zoom,
        )
    }
    fn node_rect(&self, n: &BlueprintNode, origin: Vec2, scale: f32) -> Rect {
        Rect::from_min_max(
            origin + n.position * scale,
            origin + (n.position + n.size) * scale,
        )
    }
}
fn contains(r: Rect, p: Vec2) -> bool {
    p.x >= r.min.x && p.x <= r.max.x && p.y >= r.min.y && p.y <= r.max.y
}
fn node_icon(template: editor::NodeTemplate) -> eui::IconRef {
    use cell_icons::builtin::editor as icons;
    match template {
        editor::NodeTemplate::BeginPlay => icons::EVENT,
        editor::NodeTemplate::Branch => icons::BRANCH,
        editor::NodeTemplate::Delay => icons::DELAY,
        editor::NodeTemplate::Boolean => icons::BOOLEAN,
        _ => icons::FUNCTION,
    }
}
fn node_color(template: editor::NodeTemplate) -> Color32 {
    match template.category() {
        editor::NodeCategory::Events => Color32::from_rgb(116, 46, 58),
        editor::NodeCategory::Flow => Color32::from_rgb(72, 76, 86),
        editor::NodeCategory::Data => Color32::from_rgb(50, 91, 89),
        editor::NodeCategory::Math => Color32::from_rgb(55, 90, 120),
        editor::NodeCategory::Utilities => Color32::from_rgb(82, 64, 115),
    }
}
fn color() -> Color32 {
    Color32::from_rgb(204, 211, 224)
}
fn stroke(c: Color32, width: f32) -> StrokeStyle {
    StrokeStyle { color: c, width }
}
fn text(r: &mut Renderer, p: Vec2, s: &str, size: f32) {
    r.draw_text(p, s, color(), size, None);
}
impl Widget for View {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(280., 400.)
    }
    fn layout_support(&self) -> eui::layout::LayoutSupport {
        eui::layout::LayoutSupport::Slot
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
    }
    fn is_dirty(&self) -> bool {
        self.dirty || self.painted != self.state.borrow().epoch
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.painted = self.state.borrow().epoch;
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn semantics(&self) -> eui::WidgetSemantics {
        eui::WidgetSemantics {
            role: match self.kind {
                Kind::Hierarchy => eui::SemanticsRole::Tree,
                _ => eui::SemanticsRole::Group,
            },
            label: Some(
                match self.kind {
                    Kind::Canvas => "Blueprint 画布",
                    Kind::Hierarchy => "Blueprint Hierarchy",
                    Kind::Inspector => "Blueprint 属性",
                }
                .into(),
            ),
            read_only: true,
            ..Default::default()
        }
    }
    fn collect_icon_requests(&self, collector: &mut eui::IconRequestCollector) {
        for (icon, rect, _) in self.icons(&self.state.borrow()) {
            collector.request(&icon, rect);
        }
    }
    fn render(&self, r: &mut Renderer) {
        let s = self.state.borrow();
        r.push_clip(self.bounds);
        r.draw_rect(self.bounds, Some(Color32::from_rgb(24, 27, 33)), None);
        let p = self.bounds.min;
        if matches!(self.kind, Kind::Canvas) {
            let size = self.bounds.max - p;
            for i in 0..((size.x / 24.).ceil() as usize).min(512) {
                let x = p.x + i as f32 * 24.;
                r.draw_polyline(
                    &[Vec2::new(x, p.y), Vec2::new(x, self.bounds.max.y)],
                    stroke(Color32::from_rgb(33, 37, 44), 1.),
                    false,
                );
            }
            for i in 0..((size.y / 24.).ceil() as usize).min(512) {
                let y = p.y + i as f32 * 24.;
                r.draw_polyline(
                    &[Vec2::new(p.x, y), Vec2::new(self.bounds.max.x, y)],
                    stroke(Color32::from_rgb(33, 37, 44), 1.),
                    false,
                );
            }
        }
        text(r, p + Vec2::new(14., 12.), &s.status, 12.);
        if let Some(d) = &s.document {
            match self.kind {
                Kind::Hierarchy => {
                    for (i, n) in d.nodes.iter().enumerate() {
                        let y = 42. + i as f32 * 28. - self.scroll;
                        if y < 39. {
                            continue;
                        }
                        if p.y + y > self.bounds.max.y {
                            break;
                        }
                        if s.selected == Some(n.id) {
                            r.draw_rect(
                                Rect::from_min_max(
                                    p + Vec2::new(4., y - 3.),
                                    Vec2::new(self.bounds.max.x - 4., p.y + y + 23.),
                                ),
                                Some(Color32::from_rgb(43, 62, 89)),
                                None,
                            );
                        }
                        text(r, p + Vec2::new(38., y), &n.title, 13.);
                    }
                }
                Kind::Inspector => {
                    if let Some(n) = s.selected.and_then(|id| d.node(id)) {
                        for (i, line) in [
                            n.title.clone(),
                            format!("分类  {}", n.template.category().label()),
                            format!("状态  {}", if n.enabled { "启用" } else { "禁用" }),
                            format!("引脚  {}", n.pin_count()),
                            format!("值  {}", n.property.display_value()),
                        ]
                        .iter()
                        .enumerate()
                        {
                            text(
                                r,
                                p + Vec2::new(if i == 0 { 38. } else { 16. }, 48. + i as f32 * 32.),
                                line,
                                13.,
                            );
                        }
                    } else {
                        text(r, p + Vec2::new(16., 50.), "选择节点查看属性", 13.);
                    }
                }
                Kind::Canvas => {
                    let (origin, scale) = self.transform(d);
                    let pin_position = |n: &BlueprintNode, index: usize| {
                        let pin = n.pin(index);
                        origin
                            + (n.position
                                + Vec2::new(
                                    if pin.is_some_and(|p| p.direction == PinDirection::Output) {
                                        n.size.x
                                    } else {
                                        0.
                                    },
                                    48. + index as f32 * 22.,
                                ))
                                * scale
                    };
                    for c in &d.connections {
                        if let (Some(a), Some(b)) = (d.node(c.from_node), d.node(c.to_node)) {
                            let a = pin_position(a, c.from_pin);
                            let b = pin_position(b, c.to_pin);
                            let bend = (b.x - a.x).abs().max(80.) * 0.5;
                            let c1 = a + Vec2::new(bend, 0.);
                            let c2 = b - Vec2::new(bend, 0.);
                            let points: Vec<_> = (0..=24)
                                .map(|i| {
                                    let t = i as f32 / 24.;
                                    let u = 1. - t;
                                    a * (u * u * u)
                                        + c1 * (3. * u * u * t)
                                        + c2 * (3. * u * t * t)
                                        + b * (t * t * t)
                                })
                                .collect();
                            r.draw_polyline_aa(
                                &points,
                                stroke(Color32::from_rgb(129, 170, 222), 2.),
                            );
                        }
                    }
                    for n in &d.nodes {
                        let rect = self.node_rect(n, origin, scale);
                        r.draw_rounded_rect(
                            rect,
                            5.,
                            Some(Color32::from_rgb(37, 43, 54)),
                            Some(stroke(
                                if s.selected == Some(n.id) {
                                    Color32::from_rgb(80, 158, 255)
                                } else {
                                    Color32::from_rgb(69, 80, 98)
                                },
                                if s.selected == Some(n.id) { 2. } else { 1. },
                            )),
                        );
                        r.push_clip(rect);
                        r.draw_rect(
                            Rect::from_min_max(
                                rect.min,
                                Vec2::new(rect.max.x, rect.min.y + 30. * scale),
                            ),
                            Some(node_color(n.template)),
                            None,
                        );
                        text(
                            r,
                            rect.min + Vec2::new(30., 8.) * scale,
                            &n.title,
                            13. * scale,
                        );
                        for (i, pin) in n.pins().iter().enumerate() {
                            let q = pin_position(n, i);
                            r.draw_circle(
                                q,
                                3.5 * scale,
                                Some(Color32::from_rgb(139, 185, 236)),
                                None,
                            );
                            text(
                                r,
                                Vec2::new(rect.min.x + 12. * scale, q.y - 6. * scale),
                                pin.label,
                                11. * scale,
                            );
                        }
                        r.pop_clip();
                    }
                    if d.nodes.is_empty() {
                        text(r, p + Vec2::new(32., 72.), "此 Blueprint 还没有节点", 14.);
                    }
                }
            }
        }
        for (icon, rect, tint) in self.icons(&s) {
            r.draw_icon(&icon, rect, tint);
        }
        r.pop_clip();
    }
    fn is_focusable(&self) -> bool {
        !matches!(self.kind, Kind::Inspector)
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if matches!(self.kind, Kind::Canvas) {
            if let UiEventKind::Wheel(wheel) = &event.kind {
                let document = self.state.borrow().document.clone();
                if let Some(d) = document {
                    self.zoom_at(wheel.position, wheel.delta.y, &d);
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
                return;
            }
            if let UiEventKind::Pointer(pointer) = &event.kind {
                match pointer.kind {
                    PointerEventKind::Move if self.drag.is_some() => {
                        let previous = self.drag.replace(pointer.position).unwrap();
                        self.pan += pointer.position - previous;
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                        return;
                    }
                    PointerEventKind::Up | PointerEventKind::Cancel => {
                        if self.drag.take().is_some() {
                            ctx.release_pointer();
                            ctx.stop_propagation();
                        }
                        return;
                    }
                    _ => {}
                }
            }
        }
        if matches!(self.kind, Kind::Hierarchy) {
            if let UiEventKind::Wheel(wheel) = &event.kind {
                let count = self
                    .state
                    .borrow()
                    .document
                    .as_ref()
                    .map_or(0, |d| d.nodes.len());
                self.scroll = (self.scroll - wheel.delta.y).clamp(
                    0.,
                    (count as f32 * 28. - self.bounds.height() + 44.).max(0.),
                );
                self.dirty = true;
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
            if let UiEventKind::Key(key) = &event.kind {
                let mut s = self.state.borrow_mut();
                let Some(d) = &s.document else {
                    return;
                };
                if d.nodes.is_empty() {
                    return;
                }
                let current = d
                    .nodes
                    .iter()
                    .position(|n| Some(n.id) == s.selected)
                    .unwrap_or(0);
                let index = match key.key {
                    eui::UiKey::ArrowUp => current.saturating_sub(1),
                    eui::UiKey::ArrowDown => (current + 1).min(d.nodes.len() - 1),
                    eui::UiKey::Home => 0,
                    eui::UiKey::End => d.nodes.len() - 1,
                    _ => return,
                };
                let selected = Some(d.nodes[index].id);
                s.selected = selected;
                s.actions.push(selected);
                s.epoch = s.epoch.wrapping_add(1);
                let y = index as f32 * 28.;
                if y < self.scroll {
                    self.scroll = y;
                } else if y > self.scroll + self.bounds.height() - 72. {
                    self.scroll = (y - self.bounds.height() + 72.).max(0.);
                }
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
        }
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        if pointer.kind != PointerEventKind::Down {
            return;
        }
        let mut s = self.state.borrow_mut();
        let Some(d) = &s.document else {
            return;
        };
        let selected = match self.kind {
            Kind::Canvas => {
                let (origin, scale) = self.transform(d);
                d.nodes
                    .iter()
                    .rev()
                    .find(|n| contains(self.node_rect(n, origin, scale), pointer.position))
                    .map(|n| n.id)
            }
            Kind::Hierarchy => {
                let y = pointer.position.y - self.bounds.min.y - 39. + self.scroll;
                if y < 0. {
                    return;
                }
                d.nodes.get((y / 28.) as usize).map(|n| n.id)
            }
            Kind::Inspector => return,
        };
        if matches!(self.kind, Kind::Canvas) && selected.is_none() {
            self.drag = Some(pointer.position);
            ctx.capture_pointer();
        }
        s.selected = selected;
        s.actions.push(selected);
        s.epoch = s.epoch.wrapping_add(1);
        ctx.request_focus();
        ctx.request_paint();
        ctx.stop_propagation();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replacing_document_discards_previous_document_selection_actions() {
        let views = BlueprintViews::new();
        let mut graph = BlueprintEditor::new();
        let node = graph.add_node(editor::NodeTemplate::Float, Vec2::ZERO);
        views.sync(Some(Arc::new(graph)), Some(node), "loaded".into());
        views.state.borrow_mut().actions.push(Some(node));
        views.sync(Some(Arc::new(BlueprintEditor::new())), None, "empty".into());
        assert!(views.take_actions().is_empty());
        assert!(
            views
                .state
                .borrow()
                .document
                .as_ref()
                .unwrap()
                .nodes
                .is_empty()
        );
        assert_eq!(views.state.borrow().selected, None);
    }
    #[test]
    fn canvas_fits_off_origin_author_nodes_without_mutating_positions() {
        let mut graph = BlueprintEditor::new();
        let id = graph.add_node(editor::NodeTemplate::Float, Vec2::new(-1400., 800.));
        let mut view = View::new(Kind::Canvas, Rc::new(RefCell::new(State::default())));
        view.arrange_in_slot(Rect::from_min_max(
            Vec2::new(150., 70.),
            Vec2::new(950., 670.),
        ));
        let (origin, scale) = view.transform(&graph);
        let node = graph.node(id).unwrap();
        let rect = view.node_rect(node, origin, scale);
        assert!(contains(view.bounds, rect.min));
        assert!(contains(view.bounds, rect.max));
        assert_eq!(node.position, Vec2::new(-1400., 800.));
    }
    #[test]
    fn document_canvas_zoom_isolated_and_pointer_anchored() {
        let a = BlueprintViews::new();
        let b = BlueprintViews::new();
        let mut graph = BlueprintEditor::new();
        graph.add_node(editor::NodeTemplate::Float, Vec2::new(300., 200.));
        let graph = Arc::new(graph);
        a.sync(Some(graph.clone()), None, String::new());
        b.sync(Some(graph.clone()), None, String::new());
        let mut wa = a.canvas_widget();
        let mut wb = b.canvas_widget();
        let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 600.));
        wa.arrange_in_slot(rect);
        wb.arrange_in_slot(rect);
        let va = wa.as_any_mut().downcast_mut::<View>().unwrap();
        let vb = wb.as_any_mut().downcast_mut::<View>().unwrap();
        let point = Vec2::new(200., 150.);
        let (origin, scale) = va.transform(&graph);
        let anchor = (point - origin) / scale;
        let b_before = vb.transform(&graph);
        va.zoom_at(point, 200., &graph);
        let (new_origin, new_scale) = va.transform(&graph);
        let projected = new_origin + anchor * new_scale;
        assert!((projected.x - point.x).abs() < 0.001 && (projected.y - point.y).abs() < 0.001);
        assert!(new_scale > scale);
        assert_eq!(vb.transform(&graph), b_before);
        assert_eq!(graph.nodes[0].position, Vec2::new(300., 200.));
    }
    #[test]
    fn sidebar_rebind_clears_stale_actions_but_preserves_document_and_selection() {
        let a = BlueprintViews::new();
        let b = BlueprintViews::new();
        let mut graph = BlueprintEditor::new();
        let node = graph.add_node(editor::NodeTemplate::Float, Vec2::ZERO);
        let graph = Arc::new(graph);
        b.sync(Some(graph.clone()), Some(node), String::new());
        a.state.borrow_mut().actions.push(None);
        b.state.borrow_mut().actions.push(Some(node));
        let mut sidebar = View::new(Kind::Hierarchy, a.state.clone());
        sidebar.scroll = 100.;
        sidebar.rebind(b.state.clone());
        assert!(Rc::ptr_eq(&sidebar.state, &b.state));
        assert_eq!(sidebar.scroll, 0.);
        assert!(a.take_actions().is_empty());
        assert!(b.take_actions().is_empty());
        assert!(Arc::ptr_eq(
            b.state.borrow().document.as_ref().unwrap(),
            &graph
        ));
        assert_eq!(b.state.borrow().selected, Some(node));
        sidebar.scroll = 28.;
        sidebar.rebind(b.state.clone());
        assert_eq!(sidebar.scroll, 28.);
    }
}
