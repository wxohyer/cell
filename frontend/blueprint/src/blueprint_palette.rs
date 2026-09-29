//! Blueprint template palette. Search and disclosure use standard EUI controls.
use crate::input_intent::{self as editor_input, KeyIntent, PointerPhase};
use crate::{blueprint_actions::BlueprintEditContext, blueprint_surface::CanvasGeometry};
use blueprint_editor::{BlueprintNodeRegistry, NodeTemplate};
use eui::widgets::ScrollView;
use eui::{
    Collapse, CollapseItem, CollapseStyle, DeclarativeError, EventContext, IconRef, Renderer,
    TextInput, UiAction, UiActionKind, UiActionValue, UiEvent, UiEventPhase, Widget,
    WidgetDescriptor, WidgetFactoryRegistry, WidgetId, WidgetRef,
};
use math::{Color32, Rect, Vec2};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy, Debug)]
pub struct PaletteDrop {
    pub context: BlueprintEditContext,
    pub template: NodeTemplate,
    pub point: Option<Vec2>,
    pub geometry: CanvasGeometry,
}
#[derive(Default)]
struct State {
    context: Option<BlueprintEditContext>,
    geometry: Option<CanvasGeometry>,
    writable: bool,
    generation: u64,
    preview: Option<(WidgetId, NodeTemplate, Vec2)>,
    paint_epoch: u64,
    pointer: Option<(WidgetId, Vec2)>,
    drops: Vec<PaletteDrop>,
    roots: Vec<(WidgetId, WidgetId)>,
}
#[derive(Clone, Default)]
pub struct BlueprintPalette {
    state: Rc<RefCell<State>>,
}
impl BlueprintPalette {
    pub fn new() -> Self {
        Self::default()
    }
    #[allow(dead_code)]
    pub fn widget(&self) -> WidgetRef {
        Box::new(Palette::new(self.state.clone()))
    }
    pub fn register_factories(
        &self,
        registry: &mut WidgetFactoryRegistry,
    ) -> Result<(), DeclarativeError> {
        let state = self.state.clone();
        registry.register_composite_descriptor(
            WidgetDescriptor::custom("BlueprintNodeLibrary"),
            move |_, _, _| Ok(Box::new(Palette::new(state.clone()))),
        )?;
        registry.register_layout_descriptor(
            "BlueprintNodeLibrary",
            eui::WidgetLayoutDescriptor {
                capability: eui::WidgetLayoutCapability::Slot,
                ..Default::default()
            },
        )?;
        Ok(())
    }
    pub fn set_context(
        &self,
        context: Option<BlueprintEditContext>,
        geometry: Option<CanvasGeometry>,
        writable: bool,
    ) {
        let mut s = self.state.borrow_mut();
        let appearance_changed = s.context != context
            || s.writable != writable
            || s.geometry.is_some() != geometry.is_some();
        if appearance_changed || s.geometry != geometry {
            // Geometry is a drag lease, not palette appearance. Panning must
            // revoke stale drops without repainting every fixed-size row.
            s.generation = s.generation.wrapping_add(1);
            s.drops.clear();
            let cleared_preview = s.preview.take().is_some();
            if appearance_changed || cleared_preview {
                s.paint_epoch = s.paint_epoch.wrapping_add(1);
            }
        }
        s.context = context;
        s.geometry = geometry;
        s.writable = writable;
    }
    pub fn cancel(&self) {
        let mut s = self.state.borrow_mut();
        s.generation = s.generation.wrapping_add(1);
        s.drops.clear();
        s.preview = None;
        s.paint_epoch = s.paint_epoch.wrapping_add(1);
    }
    pub fn invalidate_changed_views(&self, scene: &mut eui::UiScene) {
        let ids: Vec<_> = self
            .state
            .borrow()
            .roots
            .iter()
            .map(|(root, _)| *root)
            .collect();
        for id in ids {
            if scene.with_widget(id, |w| w.is_dirty()).unwrap_or(false) {
                scene.with_widget_mut_preserving_structure(id, |_| {});
            }
        }
    }
    pub fn take_drops(&self) -> Vec<PaletteDrop> {
        std::mem::take(&mut self.state.borrow_mut().drops)
    }
    pub fn handle_action(&self, action: &UiAction, scene: &mut eui::UiScene) -> bool {
        if action.kind != UiActionKind::ValueChanged {
            return false;
        }
        let UiActionValue::Text(query) = &action.value else {
            return false;
        };
        let root = self
            .state
            .borrow()
            .roots
            .iter()
            .find(|(_, search)| *search == action.source)
            .map(|(root, _)| *root);
        let Some(root) = root else {
            return false;
        };
        self.cancel();
        scene.with_widget_mut(root, |widget| {
            if let Some(p) = widget.as_any_mut().downcast_mut::<Palette>() {
                p.filter(query);
            }
        });
        true
    }
}
fn groups() -> Vec<(&'static str, Vec<NodeTemplate>)> {
    use NodeTemplate::*;
    let mut groups = vec![
        (
            "常用",
            vec![BeginPlay, Branch, Delay, PrintString, Boolean, FormatText],
        ),
        (
            "数据",
            vec![
                Boolean, Integer, Float, String, Text, Name, Color, Vector, Object,
            ],
        ),
        ("数学", vec![Add, Multiply]),
        ("工具", vec![PrintString, Delay, FormatText, Append]),
    ];
    // Keep existing groups and ordering; new templates follow the shared
    // registry category rather than a second manually maintained allowlist.
    for template in NodeTemplate::ALL {
        if groups
            .iter()
            .any(|(_, templates)| templates.contains(&template))
        {
            continue;
        }
        let category = template.category().label();
        if let Some((_, templates)) = groups.iter_mut().find(|(label, _)| *label == category) {
            templates.push(template);
        } else {
            groups.push((category, vec![template]));
        }
    }
    groups
}
fn matches(template: NodeTemplate, query: &str) -> bool {
    let registry = BlueprintNodeRegistry::new();
    let d = registry.definition(template);
    let text = format!(
        "{} {} {} {:?} {}",
        template.title(),
        d.label,
        d.description,
        template,
        d.aliases.join(" ")
    )
    .to_lowercase();
    query.split_whitespace().all(|word| text.contains(word))
}
fn icon(template: NodeTemplate) -> (IconRef, Color32) {
    use cell_icons::builtin::editor as i;
    match template {
        NodeTemplate::BeginPlay => (i::EVENT, Color32::from_rgb(213, 122, 135)),
        NodeTemplate::PrintString => (i::FUNCTION, Color32::from_rgb(142, 201, 243)),
        NodeTemplate::Boolean => (i::BOOLEAN, Color32::from_rgb(206, 102, 118)),
        NodeTemplate::FormatText => (i::FUNCTION, Color32::from_rgb(216, 154, 205)),
        NodeTemplate::Branch => (i::BRANCH, muted()),
        NodeTemplate::Delay
        | NodeTemplate::WaitEvent
        | NodeTemplate::HostTask
        | NodeTemplate::CallTask => (i::DELAY, muted()),
        NodeTemplate::EventParameter
        | NodeTemplate::EmitEvent
        | NodeTemplate::SubscribePublicSignal => (i::EVENT, Color32::from_rgb(213, 122, 135)),
        NodeTemplate::Compare | NodeTemplate::Not => (i::BRANCH, muted()),
        NodeTemplate::GetVariable
        | NodeTemplate::SetVariable
        | NodeTemplate::GetPublicProperty
        | NodeTemplate::SetPublicProperty => (i::FUNCTION, Color32::from_rgb(74, 174, 42)),
        NodeTemplate::SelfValue | NodeTemplate::OwnerValue | NodeTemplate::GetBinding => {
            (i::FUNCTION, Color32::from_rgb(166, 120, 226))
        }
        NodeTemplate::PublicCall => (i::FUNCTION, Color32::from_rgb(142, 201, 243)),
        _ => (i::FUNCTION, muted()),
    }
}
fn muted() -> Color32 {
    Color32::from_rgb(143, 153, 171)
}
fn empty_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}
struct Palette {
    id: WidgetId,
    bounds: Rect,
    search: TextInput,
    scroll: ScrollView,
    state: Rc<RefCell<State>>,
    query: String,
    saved: Vec<String>,
    dirty: bool,
    painted: u64,
}
impl Palette {
    fn new(state: Rc<RefCell<State>>) -> Self {
        let mut search = TextInput::new();
        search.set_placeholder("搜索节点…");
        search.style_mut().font_size = 12.;
        search.style_mut().min_size = Vec2::new(120., 28.);
        search.style_mut().padding = Vec2::new(26., 5.);
        let id = WidgetId::new_v4();
        state.borrow_mut().roots.push((id, search.id()));
        let mut scroll = ScrollView::new();
        scroll.set_padding(Vec2::ZERO);
        scroll.set_allow_horizontal_scroll(false);
        scroll.style_mut().background = Some(Color32::from_rgba_unmultiplied(0, 0, 0, 0));
        scroll.style_mut().border_width = 0.;
        scroll.style_mut().border_color = None;
        scroll.style_mut().shadow = None;
        let mut p = Self {
            id,
            bounds: empty_rect(),
            search,
            scroll,
            state,
            query: String::new(),
            saved: vec!["常用".into()],
            dirty: true,
            painted: 0,
        };
        p.rebuild();
        p
    }
    fn collapse(&self) -> &Collapse {
        self.scroll
            .content()
            .unwrap()
            .as_any()
            .downcast_ref::<Collapse>()
            .unwrap()
    }
    fn filter(&mut self, query: &str) {
        let query = query.trim().to_lowercase();
        if self.query == query {
            return;
        }
        if self.query.is_empty() {
            self.saved = self
                .collapse()
                .active_keys()
                .into_iter()
                .map(str::to_owned)
                .collect();
        }
        self.query = query;
        self.rebuild();
        self.scroll.set_scroll_offset(Vec2::ZERO);
        self.dirty = true;
    }
    fn rebuild(&mut self) {
        let mut style = CollapseStyle::default();
        style.min_width = 120.;
        style.header_height = 32.;
        style.header_padding = Vec2::new(8., 4.);
        style.body_padding = Vec2::new(0., 8.);
        style.font_size = 11.;
        style.extra_font_size = 11.;
        style.border_width = 0.;
        style.background = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        style.body_background = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        style.header_background = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        style.text_color = muted();
        style.arrow_color = muted();
        style.header_hover_background = Color32::from_rgb(36, 42, 52);
        let mut collapse = Collapse::with_style(style);
        for (key, templates) in groups() {
            let templates: Vec<_> = templates
                .into_iter()
                .filter(|t| matches(*t, &self.query))
                .collect();
            if templates.is_empty() {
                continue;
            }
            let count = templates.len();
            let body = Rows {
                id: WidgetId::new_v4(),
                bounds: empty_rect(),
                rows: templates
                    .into_iter()
                    .map(|template| {
                        let mut row = Row::new(template, self.state.clone());
                        row.owner = self.id;
                        row
                    })
                    .collect(),
                dirty: true,
            };
            let mut item = CollapseItem::new(key, key, body)
                .with_expanded(!self.query.is_empty() || self.saved.iter().any(|v| v == key));
            item.set_extra(count.to_string());
            collapse.add_item(item).expect("unique template group");
        }
        self.scroll.set_content(Box::new(collapse));
    }
}
impl Drop for Palette {
    fn drop(&mut self) {
        self.state
            .borrow_mut()
            .roots
            .retain(|(id, _)| *id != self.id);
    }
}
impl Widget for Palette {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(240., 480.)
    }
    fn layout_support(&self) -> eui::layout::LayoutSupport {
        eui::layout::LayoutSupport::Slot
    }
    fn layout(&mut self, p: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(p, p + size));
    }
    fn arrange_in_slot(&mut self, r: Rect) {
        self.bounds = r;
        self.search.arrange_in_slot(Rect::from_min_max(
            r.min + Vec2::new(8., 8.),
            Vec2::new((r.max.x - 8.).max(r.min.x + 8.), r.min.y + 36.),
        ));
        if let Some(content) = self.scroll.content_mut() {
            if let Some(collapse) = content.as_any_mut().downcast_mut::<Collapse>() {
                collapse.style_mut().min_width = r.width().max(0.);
            }
        }
        self.scroll.layout(
            r.min + Vec2::new(0., 44.),
            Vec2::new(r.width(), (r.height() - 44.).max(0.)),
        );
        self.dirty = true;
    }
    fn visit_children(&self, v: &mut dyn FnMut(&dyn Widget)) {
        v(&self.search);
        v(&self.scroll);
    }
    fn visit_children_mut(&mut self, v: &mut dyn FnMut(&mut dyn Widget)) {
        v(&mut self.search);
        v(&mut self.scroll);
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.bounds)
    }
    fn is_dirty(&self) -> bool {
        self.dirty || self.painted != self.state.borrow().paint_epoch
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.painted = self.state.borrow().paint_epoch;
        self.visit_children_mut(&mut |child| child.mark_clean());
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty {
            eui::WidgetInvalidation::Layout
        } else if self.is_dirty() {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn handle_event(&mut self, _ctx: &mut EventContext<'_>, event: &UiEvent) {
        // This ancestor receives the unscrolled position before ScrollView translates child events.
        if let Some(pointer) = editor_input::pointer(event) {
            self.state.borrow_mut().pointer = Some((self.id, pointer.position));
        }
    }
    fn overlay_descriptor(&self) -> Option<eui::OverlayDescriptor> {
        let (owner, _, point) = self.state.borrow().preview?;
        if owner != self.id {
            return None;
        }
        Some(eui::OverlayDescriptor {
            kind: eui::OverlayKind::DragPreview,
            bounds: Rect::from_min_max(point + Vec2::new(14., 14.), point + Vec2::new(206., 48.)),
            pointer_policy: eui::OverlayPointerPolicy::PassThrough,
            dismiss_policy: eui::OverlayDismissPolicy::MANUAL,
            focus_scope: false,
            portal: false,
            creates_stacking_context: false,
        })
    }
    fn collect_icon_requests(&self, c: &mut eui::IconRequestCollector) {
        c.request(
            &cell_icons::builtin::navigation::SEARCH,
            Rect::from_min_max(
                self.bounds.min + Vec2::new(15., 15.),
                self.bounds.min + Vec2::new(29., 29.),
            ),
        );
        if let Some((owner, t, p)) = self.state.borrow().preview {
            if owner == self.id {
                c.request(
                    &icon(t).0,
                    Rect::from_min_max(p + Vec2::new(22., 22.), p + Vec2::new(40., 40.)),
                );
            }
        }
    }
    fn render_overlay(&self, r: &mut Renderer) {
        let Some((owner, template, p)) = self.state.borrow().preview else {
            return;
        };
        if owner != self.id {
            return;
        }
        let bounds = Rect::from_min_max(p + Vec2::new(14., 14.), p + Vec2::new(206., 48.));
        r.draw_rounded_rect(
            bounds,
            5.,
            Some(Color32::from_rgb(38, 46, 60)),
            Some(eui::StrokeStyle::new(Color32::from_rgb(89, 126, 174), 1.)),
        );
        let (icon, tint) = icon(template);
        r.draw_icon(
            &icon,
            Rect::from_min_max(p + Vec2::new(22., 22.), p + Vec2::new(40., 40.)),
            tint,
        );
        r.draw_text(
            p + Vec2::new(48., 23.),
            template.title(),
            Color32::from_rgb(220, 228, 240),
            12.,
            None,
        );
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn render(&self, r: &mut Renderer) {
        r.push_clip(self.bounds);
        self.search.render(r);
        r.draw_icon(
            &cell_icons::builtin::navigation::SEARCH,
            Rect::from_min_max(
                self.bounds.min + Vec2::new(15., 15.),
                self.bounds.min + Vec2::new(29., 29.),
            ),
            muted(),
        );
        self.scroll.render(r);
        r.pop_clip();
    }
}
struct Rows {
    id: WidgetId,
    bounds: Rect,
    rows: Vec<Row>,
    dirty: bool,
}
impl Widget for Rows {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(160., self.rows.len() as f32 * 34.)
    }
    fn layout(&mut self, p: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(p, p + size);
        for (i, row) in self.rows.iter_mut().enumerate() {
            row.layout(p + Vec2::new(0., i as f32 * 34.), Vec2::new(size.x, 34.));
        }
        self.dirty = true;
    }
    fn visit_children(&self, v: &mut dyn FnMut(&dyn Widget)) {
        for row in &self.rows {
            v(row);
        }
    }
    fn visit_children_mut(&mut self, v: &mut dyn FnMut(&mut dyn Widget)) {
        for row in &mut self.rows {
            v(row);
        }
    }
    fn is_dirty(&self) -> bool {
        self.dirty
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.visit_children_mut(&mut |child| child.mark_clean());
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn render(&self, r: &mut Renderer) {
        for row in &self.rows {
            row.render(r);
        }
    }
}
#[derive(Clone, Copy)]
struct Drag {
    drop: PaletteDrop,
    start: Vec2,
    moved: bool,
    generation: u64,
}
struct Row {
    id: WidgetId,
    owner: WidgetId,
    bounds: Rect,
    template: NodeTemplate,
    state: Rc<RefCell<State>>,
    drag: Option<Drag>,
    dirty: bool,
    painted: u64,
}
impl Row {
    fn new(template: NodeTemplate, state: Rc<RefCell<State>>) -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: empty_rect(),
            template,
            state,
            owner: WidgetId::new_v4(),
            drag: None,
            dirty: true,
            painted: 0,
        }
    }
    fn needs_migration(&self) -> bool {
        self.template.requires_definition_context()
            && self.state.borrow().context.is_some_and(|context| {
                matches!(context.graph, blueprint_editor::GraphTarget::LegacyMain)
            })
    }
    fn intent(&self) -> Option<PaletteDrop> {
        let s = self.state.borrow();
        if !s.writable || self.needs_migration() {
            return None;
        }
        let context = s.context?;
        let geometry = s.geometry.filter(|g| g.context == context)?;
        Some(PaletteDrop {
            context,
            template: self.template,
            point: None,
            geometry,
        })
    }
    fn begin(&mut self, point: Vec2) {
        self.drag = self.intent().map(|drop| Drag {
            drop,
            start: point,
            moved: false,
            generation: self.state.borrow().generation,
        });
    }
    fn finish(&mut self, point: Vec2) {
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        let mut s = self.state.borrow_mut();
        s.preview = None;
        s.paint_epoch = s.paint_epoch.wrapping_add(1);
        if s.generation != drag.generation
            || !s.writable
            || s.context != Some(drag.drop.context)
            || s.geometry != Some(drag.drop.geometry)
        {
            return;
        }
        drag.drop.point = drag.moved.then_some(point);
        s.drops.push(drag.drop);
    }
    fn icon_rect(&self) -> Rect {
        Rect::from_min_max(
            self.bounds.min + Vec2::new(14., 8.),
            self.bounds.min + Vec2::new(32., 26.),
        )
    }
    fn add_rect(&self) -> Rect {
        Rect::from_min_max(
            Vec2::new(self.bounds.max.x - 24., self.bounds.min.y + 10.),
            Vec2::new(self.bounds.max.x - 10., self.bounds.min.y + 24.),
        )
    }
}
impl Widget for Row {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(180., 34.)
    }
    fn layout(&mut self, p: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(p, p + size);
        self.dirty = true;
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn is_dirty(&self) -> bool {
        self.dirty || self.painted != self.state.borrow().paint_epoch
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        // The row has fixed geometry; permission and drag feedback only paint.
        if self.is_dirty() {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.painted = self.state.borrow().paint_epoch;
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn collect_icon_requests(&self, c: &mut eui::IconRequestCollector) {
        c.request(&icon(self.template).0, self.icon_rect());
        c.request(&cell_icons::builtin::actions::ADD, self.add_rect());
    }
    fn semantics(&self) -> eui::WidgetSemantics {
        eui::WidgetSemantics {
            role: eui::SemanticsRole::Button,
            label: Some(if self.needs_migration() {
                format!("添加 {}（需要升级项目格式）", self.template.title())
            } else {
                format!("添加 {}", self.template.title())
            }),
            read_only: !self.state.borrow().writable || self.needs_migration(),
            ..Default::default()
        }
    }
    fn render(&self, r: &mut Renderer) {
        r.push_clip(self.bounds);
        let (icon, tint) = icon(self.template);
        r.draw_icon(
            &icon,
            self.icon_rect(),
            if self.needs_migration() {
                muted()
            } else {
                tint
            },
        );
        r.push_clip(Rect::from_min_max(
            self.bounds.min,
            Vec2::new(
                (self.bounds.max.x - 30.).max(self.bounds.min.x),
                self.bounds.max.y,
            ),
        ));
        r.draw_text(
            self.bounds.min + Vec2::new(42., 9.),
            &if self.needs_migration() {
                format!("{}（需升级）", self.template.title())
            } else {
                self.template.title().to_owned()
            },
            if self.needs_migration() {
                muted()
            } else {
                Color32::from_rgb(205, 213, 225)
            },
            12.,
            None,
        );
        r.pop_clip();
        r.draw_icon(&cell_icons::builtin::actions::ADD, self.add_rect(), muted());
        r.pop_clip();
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if self
            .drag
            .is_some_and(|d| d.generation != self.state.borrow().generation)
        {
            self.drag = None;
            ctx.release_pointer();
        }
        if let Some(pointer) = editor_input::pointer(event) {
            let point = self
                .state
                .borrow()
                .pointer
                .filter(|(owner, _)| *owner == self.owner)
                .map_or(pointer.position, |(_, point)| point);
            match pointer.phase {
                PointerPhase::Begin => {
                    self.begin(point);
                    if self.drag.is_some() {
                        ctx.capture_pointer();
                        ctx.request_focus();
                        ctx.stop_propagation();
                    }
                }
                PointerPhase::Update => {
                    if let Some(d) = &mut self.drag {
                        let v = point - d.start;
                        d.moved |= v.x * v.x + v.y * v.y > 16.;
                        let mut s = self.state.borrow_mut();
                        if s.generation == d.generation && d.moved {
                            s.preview = Some((self.owner, self.template, point));
                            s.paint_epoch = s.paint_epoch.wrapping_add(1);
                            ctx.request_paint();
                        }
                        ctx.stop_propagation();
                    }
                }
                PointerPhase::End => {
                    self.finish(point);
                    ctx.release_pointer();
                    ctx.stop_propagation();
                }
                PointerPhase::Cancel => {
                    self.drag = None;
                    let mut s = self.state.borrow_mut();
                    s.preview = None;
                    s.paint_epoch = s.paint_epoch.wrapping_add(1);
                    ctx.release_pointer();
                }
                _ => {}
            }
        } else if editor_input::is_focus_out(event) {
            self.drag = None;
            let mut s = self.state.borrow_mut();
            s.preview = None;
            s.paint_epoch = s.paint_epoch.wrapping_add(1);
            ctx.release_pointer();
        } else if editor_input::key(event) == Some(KeyIntent::Confirm) {
            if let Some(drop) = self.intent() {
                self.state.borrow_mut().drops.push(drop);
                ctx.stop_propagation();
            }
        } else if editor_input::key(event) == Some(KeyIntent::Cancel) {
            self.drag = None;
            let mut s = self.state.borrow_mut();
            s.preview = None;
            s.paint_epoch = s.paint_epoch.wrapping_add(1);
            ctx.release_pointer();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    use eui::PointerEventKind;
    fn context() -> (BlueprintEditContext, CanvasGeometry) {
        let context = BlueprintEditContext {
            graph: blueprint_editor::GraphTarget::LegacyMain,
            project: cell_id::SystemIdGenerator.generate(),
            asset: cell_id::SystemIdGenerator.generate(),
            project_revision: cell_project::ProjectRevision::new(1),
            document_revision: 1,
        };
        (
            context,
            CanvasGeometry {
                widget: WidgetId::new_v4(),
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 600.)),
                origin: Vec2::ZERO,
                scale: 1.,
                context,
                lease: 3,
            },
        )
    }
    #[test]
    fn runtime_palette_requires_declared_graph_context_without_disabling_legacy_nodes() {
        let palette = BlueprintPalette::new();
        let (context, geometry) = context();
        {
            let mut state = palette.state.borrow_mut();
            state.context = Some(context);
            state.geometry = Some(geometry);
            state.writable = true;
        }
        let runtime = Row::new(NodeTemplate::GetVariable, palette.state.clone());
        assert!(runtime.intent().is_none());
        assert!(runtime.semantics().read_only);
        assert!(runtime.semantics().label.unwrap().contains("升级"));
        assert!(
            Row::new(NodeTemplate::Float, palette.state.clone())
                .intent()
                .is_some()
        );
        let mut declared = context;
        declared.graph = blueprint_editor::GraphTarget::Definition {
            definition: cell_id::SystemIdGenerator.generate(),
            graph: cell_id::SystemIdGenerator.generate(),
        };
        let mut geometry = geometry;
        geometry.context = declared;
        {
            let mut state = palette.state.borrow_mut();
            state.context = Some(declared);
            state.geometry = Some(geometry);
        }
        assert!(!runtime.semantics().read_only);
        assert_eq!(runtime.intent().unwrap().context, declared);
    }

    #[test]
    fn real_collapse_contains_registered_templates_and_restores_user_expansion() {
        let palette = BlueprintPalette::new();
        let mut widget = Palette::new(palette.state.clone());
        assert_eq!(widget.collapse().items().len(), groups().len());
        assert_eq!(
            groups()
                .iter()
                .take(4)
                .map(|(label, _)| *label)
                .collect::<Vec<_>>(),
            vec!["常用", "数据", "数学", "工具"]
        );
        assert_eq!(widget.collapse().active_keys(), vec!["常用"]);
        let all: Vec<_> = groups().into_iter().flat_map(|(_, g)| g).collect();
        for t in NodeTemplate::ALL {
            assert!(all.contains(&t));
        }
        widget
            .scroll
            .content_mut()
            .unwrap()
            .as_any_mut()
            .downcast_mut::<Collapse>()
            .unwrap()
            .set_expanded("数学", true);
        widget.filter("PrintString");
        assert_eq!(widget.collapse().items().len(), 2);
        assert_eq!(widget.collapse().active_keys(), vec!["常用", "工具"]);
        widget.filter("");
        assert_eq!(widget.collapse().active_keys(), vec!["常用", "数学"]);
        assert!(matches(NodeTemplate::Delay, "等待"));
        assert!(matches(NodeTemplate::PrintString, "print string"));
        assert!(!matches(NodeTemplate::Float, "print"));
    }
    #[test]
    fn drag_freezes_geometry_and_context_and_cancels_on_change_or_readonly() {
        let palette = BlueprintPalette::new();
        let (c, g) = context();
        palette.set_context(Some(c), Some(g), true);
        let mut row = Row::new(NodeTemplate::BeginPlay, palette.state.clone());
        row.begin(Vec2::new(5., 5.));
        row.drag.as_mut().unwrap().moved = true;
        row.finish(Vec2::new(200., 150.));
        let drops = palette.take_drops();
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].geometry, g);
        assert_eq!(drops[0].point, Some(Vec2::new(200., 150.)));
        row.begin(Vec2::ZERO);
        let mut moved = g;
        moved.lease += 1;
        palette.set_context(Some(c), Some(moved), true);
        row.finish(Vec2::new(10., 10.));
        assert!(palette.take_drops().is_empty());
        row.begin(Vec2::ZERO);
        palette.set_context(Some(c), Some(moved), false);
        row.finish(Vec2::new(10., 10.));
        assert!(palette.take_drops().is_empty());
        assert!(row.intent().is_none());
    }
    fn assert_active_subtree_clean(widget: &dyn Widget) {
        assert_eq!(
            widget.invalidation(),
            eui::WidgetInvalidation::Clean,
            "{} retained invalidation after rendering",
            widget.type_name()
        );
        widget.visit_children(&mut assert_active_subtree_clean);
    }

    #[test]
    fn geometry_navigation_reuses_palette_layout_and_mesh_but_revokes_drag_lease() {
        let palette = BlueprintPalette::new();
        let (context, geometry) = context();
        palette.set_context(Some(context), Some(geometry), true);
        let widget = Palette::new(palette.state.clone());
        let mut scene = eui::UiScene::new(widget);
        let size = Vec2::new(260., 600.);
        scene.update(size, Default::default());
        let before = scene.update(size, Default::default());
        assert_active_subtree_clean(scene.root());
        let mut row = Row::new(NodeTemplate::Float, palette.state.clone());
        row.mark_clean();
        row.begin(Vec2::ZERO);
        let pressed_generation = row.drag.unwrap().generation;
        for step in 1..=12 {
            let mut panned = geometry;
            panned.origin += Vec2::new(step as f32 * 10., step as f32 * 5.);
            palette.set_context(Some(context), Some(panned), true);
            palette.invalidate_changed_views(&mut scene);
            // Geometry alone must retain the palette mesh. Pointer dispatch has
            // its own scene-level paint invalidation, tested separately below.
            let frame = scene.update(size, Default::default());
            assert_active_subtree_clean(scene.root());
            assert_eq!(
                frame.timings.layout_passes, 0,
                "pan must not relayout the palette"
            );
            assert!(
                !frame.timings.mesh_rebuilt,
                "pan must not repaint palette rows"
            );
            assert!(std::sync::Arc::ptr_eq(&before.mesh, &frame.mesh));
            assert!(!row.is_dirty());
        }
        // Non-idle pointer input bypasses UiScene's idle fast path. The scene
        // may rebuild its frame mesh, but no palette node may request layout.
        for step in 1..=12 {
            let frame = scene.update(
                size,
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position: size + Vec2::new(step as f32, 20.),
                        pressed: false,
                        released: false,
                    }),
                    ..Default::default()
                },
            );
            assert_eq!(frame.timings.layout_passes, 0);
            assert_active_subtree_clean(scene.root());
            assert!(!row.is_dirty());
        }
        assert_ne!(palette.state.borrow().generation, pressed_generation);
        row.finish(Vec2::new(200., 180.));
        assert!(
            palette.take_drops().is_empty(),
            "the unchanged palette mesh must not preserve an obsolete drop lease"
        );
    }

    #[test]
    fn graph_switch_rejects_old_drop_and_mismatched_canvas_geometry() {
        let palette = BlueprintPalette::new();
        let (a, geometry) = context();
        palette.set_context(Some(a), Some(geometry), true);
        let mut row = Row::new(NodeTemplate::Float, palette.state.clone());
        row.begin(Vec2::ZERO);
        assert!(row.drag.is_some());
        let b = BlueprintEditContext {
            graph: blueprint_editor::GraphTarget::Definition {
                definition: blueprint_editor::DefinitionId::from_bytes([9; 16]).unwrap(),
                graph: blueprint_editor::GraphId::from_bytes([10; 16]).unwrap(),
            },
            ..a
        };
        palette.set_context(Some(b), Some(geometry), true);
        row.finish(Vec2::ZERO);
        assert!(palette.take_drops().is_empty());
        assert!(row.intent().is_none());
        palette.set_context(
            Some(b),
            Some(CanvasGeometry {
                context: b,
                ..geometry
            }),
            true,
        );
        assert_eq!(row.intent().unwrap().context, b);
    }
    #[test]
    fn context_permission_and_availability_refresh_rows_without_layout() {
        let palette = BlueprintPalette::new();
        let (context, geometry) = context();
        palette.set_context(Some(context), Some(geometry), true);
        let mut widget = Palette::new(palette.state.clone());
        let mut row = Row::new(NodeTemplate::Float, palette.state.clone());
        widget.mark_clean();
        row.mark_clean();
        palette.set_context(Some(context), Some(geometry), false);
        assert_eq!(widget.invalidation(), eui::WidgetInvalidation::Paint);
        assert_eq!(row.invalidation(), eui::WidgetInvalidation::Paint);
        assert!(row.semantics().read_only);
        assert!(row.intent().is_none());
        palette.set_context(Some(context), Some(geometry), true);
        widget.mark_clean();
        row.mark_clean();
        let mut newer_context = context;
        newer_context.document_revision += 1;
        let mut newer_geometry = geometry;
        newer_geometry.context = newer_context;
        palette.set_context(Some(newer_context), Some(newer_geometry), true);
        assert_eq!(row.invalidation(), eui::WidgetInvalidation::Paint);
        assert_eq!(row.intent().unwrap().context, newer_context);
        assert!(!row.semantics().read_only);
        row.mark_clean();
        palette.set_context(Some(newer_context), None, true);
        assert_eq!(row.invalidation(), eui::WidgetInvalidation::Paint);
        assert!(row.intent().is_none());
    }

    #[test]
    fn geometry_change_clears_and_repaints_visible_drag_preview() {
        let palette = BlueprintPalette::new();
        let (context, geometry) = context();
        palette.set_context(Some(context), Some(geometry), true);
        let mut widget = Palette::new(palette.state.clone());
        palette.state.borrow_mut().preview =
            Some((widget.id, NodeTemplate::Float, Vec2::new(30., 40.)));
        widget.mark_clean();
        assert!(widget.overlay_descriptor().is_some());
        let mut panned = geometry;
        panned.origin += Vec2::new(10., 20.);
        palette.set_context(Some(context), Some(panned), true);
        assert!(widget.overlay_descriptor().is_none());
        assert_eq!(widget.invalidation(), eui::WidgetInvalidation::Paint);
        widget.mark_clean();
        palette.set_context(Some(context), Some(panned), true);
        assert_eq!(widget.invalidation(), eui::WidgetInvalidation::Clean);
    }

    #[test]
    fn search_cancel_invalidates_drag_without_changing_document_context() {
        let palette = BlueprintPalette::new();
        let (c, g) = context();
        palette.set_context(Some(c), Some(g), true);
        let mut row = Row::new(NodeTemplate::Float, palette.state.clone());
        row.begin(Vec2::ZERO);
        palette.cancel();
        row.finish(Vec2::new(100., 100.));
        assert!(palette.take_drops().is_empty());
        assert_eq!(palette.state.borrow().context, Some(c));
    }
    #[test]
    fn search_value_changed_routes_only_its_real_text_input() {
        let palette = BlueprintPalette::new();
        let widget = Palette::new(palette.state.clone());
        let root = widget.id;
        let search = widget.search.id();
        let mut scene = eui::UiScene::new(widget);
        let action = UiAction::new(search, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text("delay".into()));
        assert!(palette.handle_action(&action, &mut scene));
        scene.with_widget_mut(root, |w| {
            let p = w.as_any_mut().downcast_mut::<Palette>().unwrap();
            assert_eq!(p.query, "delay");
            assert_eq!(p.collapse().items().len(), 2);
        });
        let foreign = UiAction::new(WidgetId::new_v4(), UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text("float".into()));
        assert!(!palette.handle_action(&foreign, &mut scene));
    }
    #[test]
    fn drag_overlay_is_pass_through_and_leaves_library_inline() {
        let palette = BlueprintPalette::new();
        let widget = Palette::new(palette.state.clone());
        palette.state.borrow_mut().preview =
            Some((widget.id, NodeTemplate::Float, Vec2::new(30., 40.)));
        let descriptor = widget.overlay_descriptor().unwrap();
        assert_eq!(descriptor.kind, eui::OverlayKind::DragPreview);
        assert_eq!(
            descriptor.pointer_policy,
            eui::OverlayPointerPolicy::PassThrough
        );
        assert!(!descriptor.portal);
        assert!(!descriptor.focus_scope);
        palette.cancel();
        assert!(widget.overlay_descriptor().is_none());
    }
    #[test]
    fn scrolled_library_drag_releases_in_screen_coordinates() {
        let palette = BlueprintPalette::new();
        let (c, g) = context();
        palette.set_context(Some(c), Some(g), true);
        let widget = Palette::new(palette.state.clone());
        let root = widget.id;
        let mut scene = eui::UiScene::new(widget);
        let size = Vec2::new(240., 180.);
        scene.update(size, Default::default());
        scene.with_widget_mut(root, |w| {
            w.as_any_mut()
                .downcast_mut::<Palette>()
                .unwrap()
                .scroll
                .set_scroll_offset(Vec2::new(0., 50.));
        });
        scene.update(size, Default::default());
        let p = scene.root().as_any().downcast_ref::<Palette>().unwrap();
        let rows = p
            .collapse()
            .item("常用")
            .unwrap()
            .content()
            .as_any()
            .downcast_ref::<Rows>()
            .unwrap();
        let start = rows.rows[1].bounds.min + Vec2::new(60., 17.) - p.scroll.scroll_offset();
        let target = Vec2::new(500., 140.);
        for (position, kind) in [
            (start, PointerEventKind::Down),
            (target, PointerEventKind::Move),
            (target, PointerEventKind::Up),
        ] {
            scene.update(
                size,
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position,
                        pressed: kind != PointerEventKind::Up,
                        released: kind == PointerEventKind::Up,
                    }),
                    pointer_pressed: kind == PointerEventKind::Down,
                    ..Default::default()
                },
            );
        }
        let drops = palette.take_drops();
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].point, Some(target));
        assert_eq!(drops[0].template, NodeTemplate::Branch);
    }
}
